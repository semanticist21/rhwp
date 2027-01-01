//! 관계형·고정형 검사. 합성 문서의 필드·교정 표식 이름과 열거 순서, 지운 뒤 본문과 활성 필드의 소유를 검사한다.
//! 주석 갱신 2026-11-21T15:21:50+09:00. 직전 파일 변경 82f43831f492beb7f3ec8c3d4cde946225b0f150 2026-11-21T10:04:32+09:00.
//! 실물 인쇄 좌표·픽셀을 대상으로 하는 검사는 없다. 실행 근거는 `mydocs/pr/pr_9235_review.md`에 있다.
//!
//! 한컴 조판 부호 지우기·찾아가기의 갈래별 자리(`control_codes_native`)와 지우기
//! (`erase_control_codes_native`).
//!
//! 필드 꼴은 한컴 12.30 Mac이 저장한 HWPX에서 그대로 옮겼다(누름틀·날짜·파일 경로·문서 요약·
//! 메모·메일 머지·교정 부호·제목 차례). 한컴 12.30은 이것들을 지우면 필드만 풀고 글을 남긴다.
#![cfg(not(target_arch = "wasm32"))]
use rhwp::document_core::DocumentCore;
use rhwp::model::control::{Control, Field, FieldType};
use rhwp::wasm_api::HwpDocument;
use std::io::{Cursor, Read, Write};

/// HWPX 로 저장한 본문 XML 을 고쳐 다시 연다.
fn rewrite_section(core: &DocumentCore, edit: impl Fn(&str) -> String) -> DocumentCore {
    let bytes = core.export_hwpx_native().unwrap();
    let mut input = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut output = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for i in 0..input.len() {
        let mut entry = input.by_index(i).unwrap();
        let mut data = Vec::new();
        entry.read_to_end(&mut data).unwrap();
        let name = entry.name().expect("HWPX ZIP 엔트리 이름").to_string();
        if name == "Contents/section0.xml" {
            let xml = String::from_utf8(data).unwrap();
            let edited = edit(&xml);
            assert_ne!(edited, xml, "본문 XML 을 고치지 못했다");
            data = edited.into_bytes();
        }
        output
            .start_file(
                name,
                zip::write::SimpleFileOptions::default().compression_method(entry.compression()),
            )
            .unwrap();
        output.write_all(&data).unwrap();
    }
    DocumentCore::from_bytes(&output.finish().unwrap().into_inner()).unwrap()
}

/// 줄마다 한 문단인 빈 문서.
fn lines(texts: &[&str]) -> HwpDocument {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    for (i, text) in texts.iter().enumerate() {
        if i > 0 {
            let end = texts[i - 1].chars().count();
            doc.split_paragraph_native(0, i - 1, end, None).unwrap();
        }
        if !text.is_empty() {
            doc.insert_text_native(0, i, 0, text).unwrap();
        }
    }
    doc
}

#[test]
fn cell_title_and_hidden_marks_keep_their_own_paragraph() {
    let mut doc = lines(&["본문", ""]);
    let table: serde_json::Value =
        serde_json::from_str(&doc.create_table_native(0, 1, 0, 1, 2).unwrap()).unwrap();
    let para = table["paraIdx"].as_u64().unwrap() as usize;
    let control = table["controlIdx"].as_u64().unwrap() as usize;
    for cell in 0..2 {
        let path = [(control, cell, 0)];
        doc.insert_text_in_cell_by_path(0, para, &path, 0, "제목")
            .unwrap();
        assert!(doc
            .insert_title_mark_at_native(0, para, &path, 2, cell == 1)
            .unwrap());
    }
    let kinds = names(&["제목 차례", "차례 숨김"]);
    for bytes in [
        doc.export_hwp_native().unwrap(),
        doc.export_hwpx_native().unwrap(),
    ] {
        let reopened = DocumentCore::from_bytes(&bytes).unwrap();
        let codes = reopened.control_codes_native(&kinds);
        assert_eq!(codes.len(), 2);
        assert_eq!(
            (codes[0].kind, codes[0].path[0].cell_index),
            ("제목 차례", 0)
        );
        assert_eq!(
            (codes[1].kind, codes[1].path[0].cell_index),
            ("차례 숨김", 1)
        );
    }
}

#[test]
fn title_marks_roundtrip_without_moving_text_or_bookmark() {
    let mut doc = lines(&["앞✨뒤", "", "다른 제목"]);
    doc.add_bookmark_native(0, 0, 2, "same-gap").unwrap();
    let before = doc.get_bookmarks_native().unwrap();
    assert!(doc.insert_title_mark_native(0, 0, 2, false).unwrap());
    assert!(!doc.insert_title_mark_native(0, 0, 2, false).unwrap());
    assert!(doc.insert_title_mark_native(0, 0, 3, true).unwrap());
    assert!(doc.insert_title_mark_native(0, 1, 0, false).unwrap());
    assert!(doc.insert_title_mark_native(0, 2, 5, false).unwrap());
    assert!(doc.insert_title_mark_native(0, 2, 6, false).is_err());
    assert_eq!(doc.get_bookmarks_native().unwrap(), before);
    let kinds = ["제목 차례".to_string(), "차례 숨김".to_string()];
    for bytes in [
        doc.export_hwp_native().unwrap(),
        doc.export_hwpx_native().unwrap(),
    ] {
        let reopened = DocumentCore::from_bytes(&bytes).unwrap();
        assert_eq!(
            reopened
                .control_codes_native(&kinds)
                .iter()
                .map(|code| (code.kind, code.para, code.offset))
                .collect::<Vec<_>>(),
            [
                ("차례 숨김", 0, 0),
                ("제목 차례", 0, 2),
                ("제목 차례", 1, 0),
                ("제목 차례", 2, 5)
            ],
        );
        assert_eq!(
            reopened.document().sections[0]
                .paragraphs
                .iter()
                .map(|p| p.text.as_str())
                .collect::<Vec<_>>(),
            ["앞✨뒤", "", "다른 제목"],
        );
        assert_eq!(reopened.get_bookmarks_native().unwrap(), before);
    }
}

/// 구역 첫머리에 넣은 표시는 한컴 저장본처럼 구역·단 정의 뒤에 놓이고, 저장했다 열어도 그 자리다.
#[test]
fn a_title_mark_at_the_start_of_a_section_stays_behind_its_definitions() {
    let mut doc = lines(&["제목"]);
    assert!(doc.insert_title_mark_native(0, 0, 0, false).unwrap());
    let place = |doc: &DocumentCore| {
        let p = &doc.document().sections[0].paragraphs[0];
        (p.char_offsets.clone(), p.title_marks[0].pos)
    };
    let want = (vec![24, 25], 16);
    assert_eq!(place(&doc), want);
    for bytes in [
        doc.export_hwp_native().unwrap(),
        doc.export_hwpx_native().unwrap(),
    ] {
        assert_eq!(place(&DocumentCore::from_bytes(&bytes).unwrap()), want);
    }
}

#[test]
fn title_marks_keep_their_place_next_to_number_slots_and_field_ends() {
    use rhwp::model::control::AutoNumberType;
    use rhwp::model::paragraph::RangeTag;

    let mut doc = lines(&["A🌟Z", "A🌟Z"]);
    doc.insert_auto_number_at(0, 0, 2, AutoNumberType::Page)
        .unwrap();
    let start = doc.document().sections[0].paragraphs[0].char_offsets[2];
    let tag = RangeTag {
        start: start + 2,
        end: start + 4,
        tag: 0x0200_ffff,
    };
    doc.document_mut().sections[0].paragraphs[0]
        .range_tags
        .push(tag.clone());
    assert!(doc.insert_title_mark_native(0, 0, 3, false).unwrap());
    assert_eq!(
        doc.document().sections[0].paragraphs[0].range_tags[0].start,
        start + 2
    );
    assert!(doc.insert_title_mark_native(0, 0, 2, false).unwrap());

    let (_, end) = doc
        .insert_field_by_path(
            0,
            1,
            &[],
            2,
            Field {
                field_type: FieldType::Date,
                ctrl_id: rhwp::parser::tags::FIELD_DATE,
                field_id: 17,
                ..Field::default()
            },
            "X",
        )
        .unwrap();
    let end_start = doc.document().sections[0].paragraphs[1].char_offsets[end - 1] + 1;
    doc.document_mut().sections[0].paragraphs[1]
        .range_tags
        .push(RangeTag {
            start: end_start + 2,
            end: end_start + 4,
            ..tag
        });
    assert!(doc.insert_title_mark_native(0, 1, end, false).unwrap());
    assert_eq!(
        doc.document().sections[0].paragraphs[1].range_tags[0].start,
        end_start + 2
    );

    for bytes in [
        doc.export_hwp_native().unwrap(),
        doc.export_hwpx_native().unwrap(),
    ] {
        let reopened = DocumentCore::from_bytes(&bytes).unwrap();
        let codes = reopened.control_codes_native(&["제목 차례".to_string()]);
        assert_eq!(
            codes
                .iter()
                .map(|code| (code.para, code.offset))
                .collect::<Vec<_>>(),
            [(0, 2), (0, 3), (1, end)],
        );
    }
    let title = ["제목 차례".to_string()];
    assert_eq!(doc.erase_control_codes_native(&title, None).unwrap(), 3);
    assert!(doc.control_codes_native(&title).is_empty());
    let [number_paragraph, field_paragraph] = &doc.document().sections[0].paragraphs[..] else {
        panic!("두 문단이 남아야 합니다");
    };
    for (para, base) in [(number_paragraph, start), (field_paragraph, end_start)] {
        assert_eq!(
            (para.range_tags[0].start, para.range_tags[0].end),
            (base + 2, base + 4)
        );
    }
}

#[test]
fn mail_merge_keeps_boundary_typing_and_uses_the_field_kind() {
    let mut doc = lines(&["", "실제 메모 자리"]);
    let name = "MEMO/항목";
    let mark = "{{MEMO/항목}}";
    let id = 42;
    let (_, end) = doc
        .insert_field_by_path(
            0,
            0,
            &[],
            0,
            Field {
                field_type: FieldType::MailMerge,
                field_id: id,
                ctrl_id: rhwp::parser::tags::FIELD_MAILMERGE,
                command: name.to_string(),
                ..Field::default()
            },
            mark,
        )
        .unwrap();
    doc.insert_text_logical(0, 0, end as u32, "님").unwrap();
    doc.insert_text_logical(0, 0, 0, "받는 사람 ").unwrap();
    doc.insert_memo_at(0, 1, 0, 2, "작성자", name).unwrap();
    for bytes in [
        doc.export_hwp_native().unwrap(),
        doc.export_hwpx_native().unwrap(),
    ] {
        let mut reopened = DocumentCore::from_bytes(&bytes).unwrap();
        assert_eq!(
            reopened
                .control_codes_native(&["메일 머지".to_string()])
                .len(),
            1
        );
        assert_eq!(
            reopened.control_codes_native(&["메모".to_string()]).len(),
            1
        );
        let memos = reopened.get_memo_list_json();
        assert_eq!(
            serde_json::from_str::<Vec<serde_json::Value>>(&memos)
                .unwrap()
                .len(),
            1
        );
        assert!(memos.contains(name));
        let fields = reopened.field_targets_native();
        let merge_id = fields
            .iter()
            .find(|target| target.command == name && target.para == 0)
            .unwrap()
            .field_id;
        reopened
            .set_field_text_by_path(0, 0, &[], merge_id, "홍길동")
            .unwrap();
        assert_eq!(
            reopened.document().sections[0].paragraphs[0].text,
            "받는 사람 홍길동님",
        );
    }
}

fn field(id: u32, ty: &str, params: &str, content: &str) -> String {
    format!(
        r#"<hp:ctrl><hp:fieldBegin id="{id}" type="{ty}" name="" editable="0" dirty="1" zorder="-1" fieldid="{id}" metaTag=""><hp:parameters cnt="2" name=""><hp:integerParam name="Prop">8</hp:integerParam>{params}</hp:parameters></hp:fieldBegin></hp:ctrl><hp:t>{content}</hp:t><hp:ctrl><hp:fieldEnd beginIDRef="{id}" fieldid="{id}"/></hp:ctrl>"#
    )
}

fn command(value: &str) -> String {
    format!(r#"<hp:stringParam name="Command">{value}</hp:stringParam>"#)
}

/// 한컴 12.30 저장본의 필드 꼴을 줄마다 하나씩 담은 문서.
fn hancom_fields() -> DocumentCore {
    let doc = lines(&["F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9"]);
    rewrite_section(&doc, |xml| {
        let memo = r#"<hp:ctrl><hp:fieldBegin id="5" type="MEMO" name="" editable="1" dirty="1" zorder="1" fieldid="5" metaTag=""><hp:parameters cnt="3" name=""><hp:integerParam name="Prop">0</hp:integerParam><hp:stringParam name="Command">MEMO/65535/1/1/1/author/\;;</hp:stringParam><hp:integerParam name="Number">1</hp:integerParam></hp:parameters><hp:subList id="" textDirection="HORIZONTAL" lineWrap="BREAK" vertAlign="TOP" linkListIDRef="0" linkListNextIDRef="0" textWidth="0" textHeight="0" hasTextRef="0" hasNumRef="0"><hp:p id="0" paraPrIDRef="0" styleIDRef="0" pageBreak="0" columnBreak="0" merged="0"><hp:run charPrIDRef="0"><hp:t>MEMOBODY</hp:t></hp:run></hp:p></hp:subList></hp:fieldBegin></hp:ctrl><hp:t>here</hp:t><hp:ctrl><hp:fieldEnd beginIDRef="5" fieldid="5"/></hp:ctrl>"#;
        let parts = [
            (
                "F1",
                format!(
                    "<hp:t>F1 </hp:t>{}<hp:t> tail</hp:t>",
                    field(
                        1,
                        "CLICK_HERE",
                        r#"<hp:stringParam name="Command" xml:space="preserve">Clickhere:set:48:Direction:wstring:6:여기에 입력 HelpState:wstring:0:  </hp:stringParam>"#,
                        "fill",
                    )
                ),
            ),
            (
                "F2",
                format!(
                    "<hp:t>F2 </hp:t>{}",
                    field(2, "DATE", &command("\\:1년 2월 3일;0;"), "2026년 11월 13일")
                ),
            ),
            (
                "F3",
                format!(
                    "<hp:t>F3 </hp:t>{}",
                    field(3, "PATH", &command("$F"), "a.hwpx")
                ),
            ),
            (
                "F4",
                format!(
                    "<hp:t>F4 </hp:t>{}",
                    field(4, "SUMMERY", &command("$author"), "someone")
                ),
            ),
            ("F5", format!("<hp:t>F5 memo </hp:t>{memo}")),
            (
                "F6",
                format!(
                    "<hp:t>F6 mm </hp:t>{}",
                    field(6, "MAILMERGE", &command("이름"), "{{이름}}")
                ),
            ),
            (
                "F7",
                format!(
                    "<hp:t>F7 proof </hp:t>{}",
                    field(
                        7,
                        "PROOFREADING_MARKS_DELETE",
                        &command("$RevisionDelete;"),
                        "word"
                    )
                ),
            ),
            (
                "F8",
                format!(
                    "<hp:t>F8 good </hp:t>{}",
                    field(
                        8,
                        "PROOFREADING_MARKS_PRAISE",
                        &command("$RevisionPraise;"),
                        "word"
                    )
                ),
            ),
            (
                "F9",
                r#"<hp:t><hp:titleMark ignore="1"/>F9 toc</hp:t>"#.to_string(),
            ),
        ];
        let mut xml = xml.to_string();
        for (marker, replacement) in parts {
            let from = format!("<hp:t>{marker}</hp:t>");
            assert!(xml.contains(&from), "{marker} 문단이 없다");
            xml = xml.replacen(&from, &replacement, 1);
        }
        xml
    })
}

const FIELD_KINDS: [&str; 9] = [
    "누름틀",
    "현재 날짜",
    "파일 경로",
    "문서 요약",
    "메모",
    "메일 머지",
    "교정 부호:지움표",
    "교정 부호:칭찬표",
    "제목 차례",
];

const ERASED_TEXT: [&str; 9] = [
    "F1 fill tail",
    "F2 2026년 11월 13일",
    "F3 a.hwpx",
    "F4 someone",
    "F5 memo here",
    "F6 mm {{이름}}",
    "F7 proof word",
    "F8 good word",
    "F9 toc",
];

fn names(kinds: &[&str]) -> Vec<String> {
    kinds.iter().map(|k| k.to_string()).collect()
}

fn texts(core: &DocumentCore) -> Vec<String> {
    core.document().sections[0]
        .paragraphs
        .iter()
        .map(|p| p.text.clone())
        .collect()
}

fn has_fields_or_marks(core: &DocumentCore) -> bool {
    core.document().sections[0].paragraphs.iter().any(|p| {
        !p.title_marks.is_empty()
            || !p.field_ranges.is_empty()
            || p.controls.iter().any(|c| matches!(c, Control::Field(_)))
    })
}

#[test]
fn hancom_field_kinds_are_listed_in_document_order() {
    let core = hancom_fields();
    let codes = core.control_codes_native(&names(&FIELD_KINDS));
    let kinds: Vec<&str> = codes.iter().map(|c| c.kind).collect();
    assert_eq!(kinds, FIELD_KINDS);
    let paras: Vec<usize> = codes.iter().map(|c| c.para).collect();
    assert_eq!(paras, (0..9).collect::<Vec<_>>());
    // 교정 부호 묶음 이름은 모든 교정 부호를 고른다.
    let marks = core.control_codes_native(&names(&["교정 부호"]));
    assert_eq!(marks.len(), 2);
}

#[test]
fn erasing_fields_keeps_their_text_like_hancom() {
    let mut core = hancom_fields();
    let count = core
        .erase_control_codes_native(&names(&FIELD_KINDS), None)
        .unwrap();
    assert_eq!(count, 9);
    assert_eq!(texts(&core), ERASED_TEXT);
    assert!(!has_fields_or_marks(&core));
    assert!(core.control_codes_native(&names(&FIELD_KINDS)).is_empty());
    // 두 형식으로 저장해 다시 열어도 글은 남고 필드는 없다.
    for bytes in [
        core.export_hwpx_native().unwrap(),
        core.export_hwp_native().unwrap(),
    ] {
        let reopened = DocumentCore::from_bytes(&bytes).unwrap();
        assert_eq!(texts(&reopened), ERASED_TEXT);
        assert!(!has_fields_or_marks(&reopened));
        // 같은 형식으로 다시 저장해 열어도 그대로다.
        let resaved = if bytes.starts_with(b"PK") {
            reopened.export_hwpx_native()
        } else {
            reopened.export_hwp_native()
        }
        .unwrap();
        let again = DocumentCore::from_bytes(&resaved).unwrap();
        assert_eq!(texts(&again), ERASED_TEXT);
        assert!(!has_fields_or_marks(&again));
    }
}

#[test]
fn erasing_chosen_indices_leaves_the_rest() {
    let mut core = hancom_fields();
    let kinds = names(&FIELD_KINDS);
    assert_eq!(
        core.erase_control_codes_native(&kinds, Some(&[1usize, 3][..]))
            .unwrap(),
        2
    );
    let left: Vec<&str> = core
        .control_codes_native(&kinds)
        .iter()
        .map(|c| c.kind)
        .collect();
    assert_eq!(
        left,
        [
            "누름틀",
            "파일 경로",
            "메모",
            "메일 머지",
            "교정 부호:지움표",
            "교정 부호:칭찬표",
            "제목 차례"
        ]
    );
}

/// 본문·표 셀·머리말·각주에 탭을 하나씩 둔 문서.
fn tabs_everywhere() -> HwpDocument {
    let mut doc = lines(&["본문\t끝", ""]);
    let table: serde_json::Value =
        serde_json::from_str(&doc.create_table_native(0, 1, 0, 1, 1).unwrap()).unwrap();
    let table_para = table["paraIdx"].as_u64().unwrap() as usize;
    let table_ctrl = table["controlIdx"].as_u64().unwrap() as usize;
    doc.insert_text_in_cell_by_path(0, table_para, &[(table_ctrl, 0, 0)], 0, "칸\t")
        .unwrap();
    doc.create_header_footer_native(0, true, 0).unwrap();
    doc.insert_text_in_header_footer_native(0, true, 0, 0, 0, "머리\t말")
        .unwrap();
    let note: serde_json::Value =
        serde_json::from_str(&doc.insert_footnote_native(0, 0, 2).unwrap()).unwrap();
    let note_ctrl = note["controlIdx"].as_u64().unwrap() as usize;
    doc.insert_text_in_footnote_native(0, 0, note_ctrl, 0, 0, "주\t석")
        .unwrap();
    doc
}

#[test]
fn codes_in_cells_headers_and_notes_are_found_and_erased() {
    let mut doc = tabs_everywhere();
    let tab = names(&["탭"]);
    let codes = doc.control_codes_native(&tab);
    let mut areas: Vec<&str> = codes
        .iter()
        .map(|c| c.path.last().map_or("body", |s| s.area))
        .collect();
    areas.sort_unstable();
    assert_eq!(areas, ["body", "cell", "footnote", "header"]);
    assert_eq!(doc.erase_control_codes_native(&tab, None).unwrap(), 4);
    assert!(doc.control_codes_native(&tab).is_empty());
    // 내용을 품은 개체는 내용째 지운다.
    let containers = names(&["표", "머리말", "각주"]);
    assert_eq!(
        doc.erase_control_codes_native(&containers, None).unwrap(),
        3
    );
    assert!(doc.control_codes_native(&containers).is_empty());
    let section = &doc.document().sections[0];
    assert_eq!(section.paragraphs[0].text, "본문끝");
    assert!(section.paragraphs.iter().all(|p| p
        .controls
        .iter()
        .all(|c| matches!(c, Control::SectionDef(_) | Control::ColumnDef(_)))));
    // 표만 있던 문단은 빈 문단으로 남는다.
    assert!(section.paragraphs[1..].iter().all(|p| p.text.is_empty()));
    let reopened = DocumentCore::from_bytes(&doc.export_hwp_native().unwrap()).unwrap();
    assert_eq!(texts(&reopened)[0], "본문끝");
}

#[test]
fn revision_marks_map_to_hancom_names() {
    // 한컴 12.30 교정 부호 넣기가 저장한 종류·명령과 그 목록 이름.
    let marks = [
        ("SIGN", "$RevisionSign;1;", "교정 부호:띄움표"),
        ("SIGN", "$RevisionSign?XX;15;", "교정 부호:넣음표"),
        ("SIGN", "$RevisionSign?.;14;", "교정 부호:부호 넣음표"),
        ("SIGN", "$RevisionSign;2;", "교정 부호:줄 바꿈표"),
        ("SIGN", "$RevisionSign;3;", "교정 부호:줄 비움표"),
        (
            "SIMPLECHANGE",
            "$RevisionSimpleChange?KK;",
            "교정 부호:고침표",
        ),
        ("CLIPPING", "$RevisionClipping;", "교정 부호:뺌표"),
        ("ATTACH", "$RevisionAttach;", "교정 부호:붙임표"),
        ("LINEATTACH", "$RevisionLineAttach;", "교정 부호:줄 붙임표"),
        ("SAWTOOTH", "$RevisionSawtooth;", "교정 부호:톱니표"),
        ("THINKING", "$RevisionThinking;", "교정 부호:생각표"),
        ("LINE", "$RevisionLine;", "교정 부호:줄표"),
        ("TRANSFER", "$RevisionTransfer", "교정 부호:자리 바꿈표"),
        ("LINELINK", "$RevisionLineLink;", "교정 부호:줄 이음표"),
        (
            "LINETRANSFER",
            "$RevisionLineTransfer",
            "교정 부호:줄 서로 바꿈표",
        ),
        (
            "RIGHTMOVE",
            "$RevisionRightMove;4000;2000;",
            "교정 부호:오른 자리 옮김표",
        ),
        (
            "LEFTMOVE",
            "$RevisionLeftMove;0;2000;",
            "교정 부호:왼 자리 옮김표",
        ),
        (
            "SPLIT",
            "$RevisionSplit;65536;1;",
            "교정 부호:자리바꿈 나눔표",
        ),
        (
            "SPLIT",
            "$RevisionSplit;65537;1;",
            "교정 부호:줄 서로 바꿈 나눔표",
        ),
        ("HYPERLINK", "|설명;0;0;0;", "교정 부호:자료 연결"),
    ];
    let markers: Vec<String> = (0..marks.len()).map(|i| format!("M{i}")).collect();
    let doc = lines(&markers.iter().map(String::as_str).collect::<Vec<_>>());
    let core = rewrite_section(&doc, |xml| {
        let mut xml = xml.to_string();
        for (i, (ty, cmd, _)) in marks.iter().enumerate() {
            let replacement = format!(
                "<hp:t>M{i} </hp:t>{}",
                field(
                    100 + i as u32,
                    &format!("PROOFREADING_MARKS_{ty}"),
                    &command(cmd),
                    "abcd"
                )
            );
            xml = xml.replacen(&format!("<hp:t>M{i}</hp:t>"), &replacement, 1);
        }
        xml
    });
    let expected: Vec<&str> = marks.iter().map(|(_, _, name)| *name).collect();
    let found: Vec<&str> = core
        .control_codes_native(&names(&expected))
        .iter()
        .map(|c| c.kind)
        .collect();
    assert_eq!(found, expected);
}

#[test]
fn erasing_a_multi_paragraph_table_of_contents_keeps_its_text() {
    // 한컴 12.30 차례 만들기(필드로 넣기)는 차례 전체를 여러 문단에 걸친 TABLEOFCONTENTS 필드로 감싼다.
    // 조판 부호 지우기로 차례를 지우면 필드만 사라지고 차례 글은 남는다.
    let doc = lines(&["T1", "T2", "T3"]);
    let mut core = rewrite_section(&doc, |xml| {
        let begin = r#"<hp:ctrl><hp:fieldBegin id="9" type="TABLEOFCONTENTS" name="" editable="0" dirty="0" zorder="-1" fieldid="9" metaTag=""><hp:parameters cnt="1" name=""><hp:integerParam name="Prop">8</hp:integerParam></hp:parameters></hp:fieldBegin></hp:ctrl><hp:t>T1</hp:t>"#;
        let end = r#"<hp:t>T3</hp:t><hp:ctrl><hp:fieldEnd beginIDRef="9" fieldid="9"/></hp:ctrl>"#;
        xml.replacen("<hp:t>T1</hp:t>", begin, 1)
            .replacen("<hp:t>T3</hp:t>", end, 1)
    });
    let toc = names(&["차례"]);
    assert_eq!(core.control_codes_native(&toc).len(), 1);
    assert_eq!(core.erase_control_codes_native(&toc, None).unwrap(), 1);
    let clean = |core: &DocumentCore| {
        core.document().sections[0].paragraphs.iter().all(|p| {
            p.orphan_field_ends.is_empty()
                && !p.controls.iter().any(|c| matches!(c, Control::Field(_)))
        })
    };
    assert_eq!(texts(&core), ["T1", "T2", "T3"]);
    assert!(clean(&core));
    for bytes in [
        core.export_hwpx_native().unwrap(),
        core.export_hwp_native().unwrap(),
    ] {
        let reopened = DocumentCore::from_bytes(&bytes).unwrap();
        assert_eq!(texts(&reopened), ["T1", "T2", "T3"]);
        assert!(clean(&reopened));
    }
}

#[test]
fn active_field_keeps_next_typed_character_after_erasing_an_earlier_mark() {
    let mut doc = rhwp::wasm_api::HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    doc.insert_text_native(0, 0, 0, "앞  뒤").unwrap();
    doc.insert_click_here_field_at(0, 0, 2, "안내문", "메모", "남을 필드", true)
        .unwrap();
    doc.set_field_value_by_name("남을 필드", "AB").unwrap();
    doc.set_page_hide_native(0, 0, true, false, false, false, false, false)
        .unwrap();
    let fields: serde_json::Value = serde_json::from_str(&doc.get_field_list_json()).unwrap();
    let end = fields[0]["endCharIdx"].as_u64().unwrap() as usize;
    assert!(doc.set_active_field(0, 0, end));
    assert_eq!(
        doc.erase_control_codes_native(&["감추기".into()], None)
            .unwrap(),
        1
    );
    doc.insert_text_native(0, 0, end, "C").unwrap();
    let field: serde_json::Value =
        serde_json::from_str(&doc.get_field_value_by_name("남을 필드").unwrap()).unwrap();
    assert_eq!(field["value"], "ABC");
}

/// 한컴 12.30 Mac(2026-11-26): 문서 전체 지우기는 바탕쪽·숨은 설명 안의 탭도 지우고 메모 본문 안은
/// 그대로 둔다. 블록 지우기·찾아가기 목록에는 캐럿 주소가 없는 그 자리를 넣지 않는다.
#[test]
fn erasing_the_whole_document_reaches_master_pages_and_hidden_comments() {
    let mut doc = lines(&["본\t문"]);
    let created: serde_json::Value = serde_json::from_str(
        &doc.create_master_page_native(0, r#"{"applyTo":0}"#)
            .unwrap(),
    )
    .unwrap();
    let apply_to = created["applyTo"].as_u64().unwrap() as u8;
    doc.insert_text_in_header_footer_native(0, true, apply_to, 0, 0, "바\t탕")
        .unwrap();
    // 숨은 설명은 한컴 12.30 저장본의 꼴로 본문 앞에 넣는다.
    let mut doc = rewrite_section(&doc, |xml| {
        xml.replacen(
            "<hp:t>본",
            r#"<hp:ctrl><hp:hiddenComment><hp:subList id="" textDirection="HORIZONTAL" lineWrap="BREAK" vertAlign="TOP" linkListIDRef="0" linkListNextIDRef="0" textWidth="0" textHeight="0" hasTextRef="0" hasNumRef="0"><hp:p id="0" paraPrIDRef="0" styleIDRef="0" pageBreak="0" columnBreak="0" merged="0"><hp:run charPrIDRef="0"><hp:t>숨<hp:tab width="4000" leader="0" type="1"/>설명</hp:t></hp:run></hp:p></hp:subList></hp:hiddenComment></hp:ctrl><hp:t>본"#,
            1,
        )
    });
    let tab = names(&["탭"]);
    // 찾아가기·블록 지우기 목록은 본문 탭만 준다.
    assert_eq!(doc.control_codes_native(&tab).len(), 1);
    assert_eq!(doc.erase_control_codes_native(&tab, None).unwrap(), 3);
    let master_text = |core: &DocumentCore| {
        core.document().sections[0].section_def.master_pages[0].paragraphs[0]
            .text
            .clone()
    };
    let comment_text = |core: &DocumentCore| {
        core.document().sections[0].paragraphs[0]
            .controls
            .iter()
            .find_map(|c| match c {
                Control::HiddenComment(h) => Some(h.paragraphs[0].text.clone()),
                _ => None,
            })
            .unwrap()
    };
    assert_eq!(texts(&doc), ["본문"]);
    assert_eq!(master_text(&doc), "바탕");
    assert_eq!(comment_text(&doc), "숨설명");
    for bytes in [
        doc.export_hwp_native().unwrap(),
        doc.export_hwpx_native().unwrap(),
    ] {
        let reopened = DocumentCore::from_bytes(&bytes).unwrap();
        assert_eq!(master_text(&reopened), "바탕");
        assert_eq!(comment_text(&reopened), "숨설명");
    }
}

/// 숨은 설명(본문 문단과 표 칸)의 링크도 본문 링크처럼 풀고, 링크를 걸 때 덮은 글자색·밑줄을 되돌린다.
/// 저장한 파일을 다시 연 뒤에 지워도 같다. 필드 목록에는 숨은 설명 안 링크를 넣지 않는다.
#[test]
fn erasing_hyperlinks_in_hidden_comments_restores_their_format() {
    use rhwp::document_core::hyperlink::HyperlinkTarget;
    use rhwp::model::paragraph::Paragraph;
    use rhwp::model::style::UnderlineType;
    let link = |doc: &mut HwpDocument, text: &str| {
        doc.insert_text_native(0, 0, 0, text).unwrap();
        let len = text.chars().count();
        let target = HyperlinkTarget::body(0, 0);
        doc.insert_hyperlink_native(&target, 0, len, &format!("mailto:{text}"))
            .unwrap();
        doc.apply_char_format_native(
            0,
            0,
            0,
            len,
            r##"{"textColor":"#0000ff","underline":true}"##,
        )
        .unwrap();
    };
    let mut doc = lines(&["", ""]);
    link(&mut doc, "body@a.kr");
    let table: serde_json::Value =
        serde_json::from_str(&doc.create_table_native(0, 1, 0, 1, 1).unwrap()).unwrap();
    let at = |key: &str| table[key].as_u64().unwrap() as usize;
    let (table_para, table_control) = (at("paraIdx"), at("controlIdx"));
    for (para, path, offset, text) in [
        (0, vec![], 9, "note@a.kr"),
        (table_para, vec![(table_control, 0, 0)], 0, "cell@a.kr"),
    ] {
        let inserted: serde_json::Value = serde_json::from_str(
            &doc.insert_hidden_comment_native(0, para, &path, offset)
                .unwrap(),
        )
        .unwrap();
        let control = inserted["controlIdx"].as_u64().unwrap() as usize;
        let mut sub = HwpDocument::from(
            doc.hidden_comment_document(0, para, &path, control)
                .unwrap(),
        );
        link(&mut sub, text);
        doc.set_hidden_comment_from(0, para, &path, control, sub.document())
            .unwrap();
    }

    fn walk(paragraphs: &[Paragraph], out: &mut Vec<Paragraph>) {
        for p in paragraphs {
            if p.text.contains('@') {
                out.push(p.clone());
            }
            for c in &p.controls {
                match c {
                    Control::HiddenComment(h) => walk(&h.paragraphs, out),
                    Control::Table(t) => t.cells.iter().for_each(|c| walk(&c.paragraphs, out)),
                    _ => {}
                }
            }
        }
    }
    // 글, 링크 수, 파랗거나 밑줄 친 글자 모양이 남았는지.
    let state = |core: &DocumentCore| {
        let mut found = Vec::new();
        walk(&core.document().sections[0].paragraphs, &mut found);
        let mut rows: Vec<(String, usize, bool)> = found
            .iter()
            .map(|p| {
                let links = p
                    .controls
                    .iter()
                    .filter(
                        |c| matches!(c, Control::Field(f) if f.field_type == FieldType::Hyperlink),
                    )
                    .count();
                let shapes = &core.document().doc_info.char_shapes;
                let styled = (0..p.text.chars().count()).any(|i| {
                    let shape = &shapes[p.char_shape_id_at(i).unwrap() as usize];
                    shape.text_color != 0 || shape.underline_type != UnderlineType::None
                });
                (p.text.clone(), links, styled)
            })
            .collect();
        rows.sort();
        rows
    };
    let expected = |links: usize, styled: bool| {
        ["body@a.kr", "cell@a.kr", "note@a.kr"].map(|text| (text.to_string(), links, styled))
    };
    let kind = names(&["하이퍼링크"]);
    let check = |label: &str, core: &mut DocumentCore| {
        assert_eq!(state(core), expected(1, true), "{label}: 지우기 전");
        assert_eq!(
            core.hyperlink_targets_native().len(),
            1,
            "{label}: 링크 문단"
        );
        assert_eq!(
            core.control_codes_native(&kind).len(),
            1,
            "{label}: 찾아가기"
        );
        let erased = core.erase_control_codes_native(&kind, None).unwrap();
        assert_eq!(erased, 3, "{label}");
        assert_eq!(state(core), expected(0, false), "{label}: 지운 뒤");
        for bytes in [
            core.export_hwp_native().unwrap(),
            core.export_hwpx_native().unwrap(),
        ] {
            let reopened = DocumentCore::from_bytes(&bytes).unwrap();
            assert_eq!(state(&reopened), expected(0, false), "{label}: 저장본");
        }
    };
    for (label, bytes) in [
        ("HWP 다시 열기", doc.export_hwp_native().unwrap()),
        ("HWPX 다시 열기", doc.export_hwpx_native().unwrap()),
    ] {
        check(label, &mut DocumentCore::from_bytes(&bytes).unwrap());
    }
    // 앱은 블록에서 고른 자리만 번호로 지운다. 숨은 설명 하나를 골라도 나머지 링크는 그대로다.
    let mut block = DocumentCore::from_bytes(&doc.export_hwpx_native().unwrap()).unwrap();
    let index = block
        .control_codes_deep_native(&kind)
        .iter()
        .position(|code| code.para == 0 && !code.path.is_empty())
        .unwrap();
    let erased = block
        .erase_control_codes_deep_native(&kind, &[index])
        .unwrap();
    assert_eq!(erased, 1, "블록");
    let mut left = expected(1, true);
    left[2] = ("note@a.kr".to_string(), 0, false);
    assert_eq!(state(&block), left, "블록");
    check("편집 중", &mut doc);
}

#[test]
fn erasing_master_pages_skips_codes_inside_them() {
    let mut doc = lines(&["본문"]);
    doc.create_master_page_native(0, r#"{"applyTo":0}"#)
        .unwrap();
    doc.insert_text_in_header_footer_native(0, true, 16, 0, 0, "바\t탕")
        .unwrap();
    assert_eq!(
        doc.erase_control_codes_native(&names(&["바탕쪽", "탭"]), None)
            .unwrap(),
        1
    );
    assert!(doc.document().sections[0]
        .section_def
        .master_pages
        .is_empty());
}

/// 메모는 개체 하나에만 달려 있고, 그 사이의 떠 있는 글상자마다 수식이 있다. 바깥 수식과 함께 메모가 사라지면
/// 글상자의 번호가 당겨지므로 안쪽 수식을 먼저 지워야 한다.
#[test]
fn erasing_an_object_with_its_memo_still_reaches_the_boxes_between_them() {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core.insert_text_native(0, 0, 0, "가나").unwrap();
    core.insert_memo_json_native(0, 0, 0, 2, r#"{"author":"저자","text":"메모"}"#)
        .unwrap();
    for _ in 0..3 {
        core.create_shape_control_native(
            0,
            0,
            1,
            9000,
            6000,
            0,
            0,
            false,
            "InFrontOfText",
            "textbox",
            false,
            false,
            &[],
        )
        .unwrap();
    }
    core.insert_equation_native(0, 0, 1, "x", 1000, 0).unwrap();
    // 메모를 단 글을 지워 수식에만 남긴다.
    for _ in 0..2 {
        core.delete_text_native(0, 0, 0, 1).unwrap();
    }
    let kinds = |core: &DocumentCore| -> String {
        (core.document().sections[0].paragraphs[0].controls.iter())
            .filter_map(|control| match control {
                Control::Field(_) => Some('메'),
                Control::Shape(_) => Some('상'),
                Control::Equation(_) => Some('수'),
                _ => None,
            })
            .collect()
    };
    let count = core.document().sections[0].paragraphs[0].controls.len();
    for control in 0..count {
        if matches!(
            core.document().sections[0].paragraphs[0].controls[control],
            Control::Shape(_)
        ) {
            core.insert_equation_by_path_native(0, 0, &[(control, 0, 0)], 0, "y", 1000, 0)
                .unwrap();
        }
    }
    assert_eq!(kinds(&core), "메상상상수");
    let erased = core
        .erase_control_codes_native(&["수식".to_string()], None)
        .unwrap();
    assert_eq!(erased, 4);
    assert_eq!(kinds(&core), "상상상");
    assert!(core.control_codes_native(&["수식".to_string()]).is_empty());
}
