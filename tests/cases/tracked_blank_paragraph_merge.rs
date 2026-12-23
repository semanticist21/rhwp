//! 변경을 기록하며 글을 모두 지운 문단은 비어 보이지만 지운 원문을 품는다. 그 문단을 앞뒤 문단과 합쳐도
//! 저장한 파일에 원문이 남아 거절하면 돌아와야 한다.
use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::model::page::ColumnDef;
use rhwp::model::paragraph::{ColumnBreakType, Paragraph};
use rhwp::model::style::{Alignment, ParaShapeMods};
use rhwp::model::track_change::{self as tc, TrackedItem};

const AUTHOR: &str = "검토자";
const DATE: &str = "2026-12-23T06:15:00Z";

#[derive(Clone, Copy, Debug, PartialEq)]
enum Area {
    Body,
    Cell,
    Note,
    Header,
    TextBox,
}

/// 지운 문단을 합치는 길.
#[derive(Clone, Copy, Debug)]
enum Join {
    /// 앞 문단 끝까지 지운다(빈 줄에서 Backspace, 앞 문단 끝부터 고른 Delete).
    Previous,
    /// 줄 끝까지 골라 지워 뒤 문단이 올라온다.
    Next,
    /// 기록을 끄고 빈 줄에서 Backspace를 누른다.
    Unrecorded,
}

struct Host {
    core: DocumentCore,
    area: Area,
    parent: usize,
    control: usize,
}

fn index(json: &str, key: &str) -> usize {
    let value: serde_json::Value = serde_json::from_str(json).unwrap();
    value[key].as_u64().unwrap() as usize
}

fn paragraphs(core: &DocumentCore, area: Area) -> &[Paragraph] {
    let body = &core.document().sections[0].paragraphs;
    if area == Area::Body {
        return body;
    }
    body.iter()
        .flat_map(|p| &p.controls)
        .find_map(|control| match (area, control) {
            (Area::Cell, Control::Table(table)) => Some(&table.cells[0].paragraphs[..]),
            (Area::Note, Control::Footnote(note)) => Some(&note.paragraphs[..]),
            (Area::Header, Control::Header(header)) => Some(&header.paragraphs[..]),
            (Area::TextBox, Control::Shape(shape)) => {
                Some(&shape.drawing()?.text_box.as_ref()?.paragraphs[..])
            }
            _ => None,
        })
        .unwrap()
}

/// 각주 첫 문단은 번호 자리 공백으로 시작하므로 앞뒤 공백은 견주지 않는다.
fn lines(core: &DocumentCore, area: Area) -> Vec<String> {
    paragraphs(core, area)
        .iter()
        .map(|p| p.text.trim().to_string())
        .collect()
}

impl Host {
    /// 영역에 `앞`, `성명`, `끝` 세 문단을 둔다.
    fn new(area: Area) -> Self {
        let mut core = DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();
        let (parent, control) = match area {
            Area::Body => (0, 0),
            Area::Cell => {
                let table = core.create_table_native(0, 0, 0, 1, 1).unwrap();
                (index(&table, "paraIdx"), index(&table, "controlIdx"))
            }
            Area::Note => {
                let note = core.insert_footnote_native(0, 0, 0).unwrap();
                (index(&note, "paraIdx"), index(&note, "controlIdx"))
            }
            Area::Header => {
                core.create_header_footer_native(0, true, 0).unwrap();
                let controls = &core.document().sections[0].paragraphs[0].controls;
                let header = |c: &Control| matches!(c, Control::Header(_));
                (0, controls.iter().position(header).unwrap())
            }
            Area::TextBox => {
                let shape = core
                    .create_shape_control_native(
                        0,
                        0,
                        0,
                        9000,
                        9000,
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
                (index(&shape, "paraIdx"), index(&shape, "controlIdx"))
            }
        };
        let mut host = Self {
            core,
            area,
            parent,
            control,
        };
        for (at, text) in ["앞", "성명", "끝"].into_iter().enumerate() {
            if at > 0 {
                host.split(at - 1);
            }
            host.append(at, text);
        }
        assert_eq!(lines(&host.core, area), ["앞", "성명", "끝"], "{area:?}");
        host
    }

    fn length(&self, at: usize) -> usize {
        paragraphs(&self.core, self.area)[at].text.chars().count()
    }

    fn place(&self, at: usize) -> (usize, Vec<(usize, usize, usize)>) {
        if self.area == Area::Body {
            (at, vec![])
        } else {
            (self.parent, vec![(self.control, 0, at)])
        }
    }

    fn append(&mut self, at: usize, text: &str) {
        let (end, (para, path)) = (self.length(at), self.place(at));
        let (core, control) = (&mut self.core, self.control);
        match self.area {
            Area::Body => core.insert_text_native(0, para, end, text),
            Area::Cell | Area::TextBox => {
                core.insert_text_in_cell_by_path(0, para, &path, end, text)
            }
            Area::Note => core.insert_text_in_footnote_native(0, para, control, at, end, text),
            Area::Header => core.insert_text_in_header_footer_native(0, true, 0, at, end, text),
        }
        .unwrap();
    }

    /// 문단 끝에서 Enter를 누른다.
    fn split(&mut self, at: usize) {
        self.split_at(at, self.length(at));
    }

    fn split_at(&mut self, at: usize, end: usize) {
        let (para, path) = self.place(at);
        let (core, control) = (&mut self.core, self.control);
        match self.area {
            Area::Body => core.split_paragraph_native(0, para, end, None),
            Area::Cell | Area::TextBox => {
                core.split_paragraph_in_cell_by_path(0, para, &path, end, None)
            }
            Area::Note => core.split_paragraph_in_footnote_native(0, para, control, at, end, None),
            Area::Header => core.split_paragraph_in_header_footer_native(0, true, 0, at, end, None),
        }
        .unwrap();
    }

    fn merge(&mut self, at: usize) {
        let (para, path) = self.place(at);
        let (core, control) = (&mut self.core, self.control);
        match self.area {
            Area::Body => core.merge_paragraph_native(0, para),
            Area::Cell | Area::TextBox => core.merge_paragraph_in_cell_by_path(0, para, &path),
            Area::Note => core.merge_paragraph_in_footnote_native(0, para, control, at),
            Area::Header => core.merge_paragraph_in_header_footer_native(0, true, 0, at),
        }
        .unwrap();
    }

    fn align(&mut self, at: usize, alignment: Alignment) {
        let base = paragraphs(&self.core, self.area)[at].para_shape_id;
        let mods = ParaShapeMods {
            alignment: Some(alignment),
            ..Default::default()
        };
        let document = self.core.document_mut();
        let shape = document.find_or_create_para_shape(base, &mods);
        let body = &mut document.sections[0].paragraphs;
        let list = if self.area == Area::Body {
            body
        } else {
            match &mut body[self.parent].controls[self.control] {
                Control::Table(table) => &mut table.cells[0].paragraphs,
                Control::Footnote(note) => &mut note.paragraphs,
                Control::Header(header) => &mut header.paragraphs,
                Control::Shape(shape) => {
                    let text_box = &mut shape.drawing_mut().unwrap().text_box;
                    &mut text_box.as_mut().unwrap().paragraphs
                }
                other => panic!("{other:?}"),
            }
        };
        list[at].para_shape_id = shape;
    }

    /// `성명`을 기록하며 지운다. 문단은 빈 줄로 남는다.
    fn erase(&mut self) {
        let (para, path) = self.place(1);
        self.core
            .record_text_edit(0, para, &path, 0, 2, "", AUTHOR, DATE, true)
            .unwrap();
        assert_eq!(lines(&self.core, self.area), ["앞", "", "끝"]);
    }

    /// 앱처럼 문단 끝의 삭제를 기록한 뒤 `at` 문단을 앞 문단에 합친다.
    fn join(&mut self, at: usize) {
        let (end, (para, path)) = (self.length(at - 1), self.place(at - 1));
        self.core
            .record_boundary_before_merge(0, para, &path, end, AUTHOR, DATE)
            .unwrap();
        self.merge(at);
    }
}

fn reopened(core: &DocumentCore) -> [(&'static str, DocumentCore); 2] {
    [
        ("HWP", core.export_hwp_native().unwrap()),
        ("HWPX", core.export_hwpx_native().unwrap()),
    ]
    .map(|(name, bytes)| (name, DocumentCore::from_bytes(&bytes).unwrap()))
}

fn decide_all(core: &mut DocumentCore, accept: bool, case: &str) {
    let count = tc::change_records(&core.document().doc_info).count() as u32;
    for id in (1..=count).rev() {
        core.decide_text_change(id, accept)
            .unwrap_or_else(|e| panic!("{case} accept={accept} id={id}: {e}"));
    }
    assert!(!tc::has_changes(&core.document().doc_info), "{case}");
}

#[test]
fn a_deleted_paragraph_joined_to_its_neighbour_comes_back_when_rejected() {
    for area in AREAS {
        for join in [Join::Previous, Join::Next, Join::Unrecorded] {
            let case = format!("{area:?} {join:?}");
            let mut host = Host::new(area);
            let before = host.core.save_snapshot_native();
            host.erase();
            let (changes, rejected) = match join {
                Join::Previous => {
                    host.join(1);
                    (2, vec!["앞", "성명", "끝"])
                }
                Join::Next => {
                    host.join(2);
                    (2, vec!["앞", "성명", "끝"])
                }
                Join::Unrecorded => {
                    host.merge(1);
                    (1, vec!["앞성명", "끝"])
                }
            };
            let mut core = host.core;
            assert_eq!(lines(&core, area), ["앞", "끝"], "{case}");
            core.check_position_marks_native().unwrap();
            for (format, mut opened) in reopened(&core) {
                let case = format!("{case} {format}");
                assert_eq!(lines(&opened, area), ["앞", "끝"], "{case}");
                let records = tc::change_records(&opened.document().doc_info).count();
                assert_eq!(records, changes, "{case}");
                let joined = opened.save_snapshot_native();
                decide_all(&mut opened, false, &case);
                assert_eq!(lines(&opened, area), rejected, "{case} 거절");
                opened.restore_snapshot_native(joined).unwrap();
                decide_all(&mut opened, true, &case);
                assert_eq!(lines(&opened, area), ["앞", "끝"], "{case} 수락");
            }
            // 다시 열지 않은 문서와, 되돌리고 다시 실행한 문서도 원문을 지닌다.
            let after = core.save_snapshot_native();
            core.restore_snapshot_native(before).unwrap();
            assert_eq!(lines(&core, area), ["앞", "성명", "끝"], "{case} 되돌리기");
            assert!(!tc::has_changes(&core.document().doc_info), "{case}");
            core.restore_snapshot_native(after).unwrap();
            decide_all(&mut core, false, &case);
            assert_eq!(lines(&core, area), rejected, "{case} 다시 실행 뒤 거절");
        }
    }
}

/// 지운 문단은 남는 글이 없으므로 앞의 빈 문단이 그 글자 모양을 이어받지 않는다.
#[test]
fn an_empty_paragraph_keeps_its_character_shape_when_a_deleted_one_joins_it() {
    let mut host = Host::new(Area::Body);
    let core = &mut host.core;
    core.delete_text_native(0, 0, 0, 1).unwrap();
    core.apply_char_format_native(0, 1, 0, 2, r#"{"bold":true}"#)
        .unwrap();
    let shape =
        |core: &DocumentCore, at: usize| paragraphs(core, Area::Body)[at].char_shape_id_at(0);
    let own = shape(core, 0);
    assert_ne!(own, shape(core, 1));
    core.record_text_edit(0, 1, &[], 0, 2, "", AUTHOR, DATE, true)
        .unwrap();
    host.join(1);
    assert_eq!(shape(&host.core, 0), own);
    for (format, mut opened) in reopened(&host.core) {
        assert_eq!(lines(&opened, Area::Body), ["", "끝"], "{format}");
        decide_all(&mut opened, false, format);
        assert_eq!(lines(&opened, Area::Body), ["", "성명", "끝"], "{format}");
    }
}

/// 넣은 문단 끝을 기록 없이 지우면 그 표지는 합친 문단의 끝을 가리키지 않는다. 남으면 거절할 때 뒤 문단까지 붙는다.
#[test]
fn an_inserted_paragraph_end_does_not_move_to_the_end_of_the_blank_line_joined_to_it() {
    let mut host = Host::new(Area::Body);
    host.split(1);
    host.core
        .record_paragraph_boundary(0, 1, &[], 2, None, AUTHOR, DATE)
        .unwrap();
    assert_eq!(lines(&host.core, Area::Body), ["앞", "성명", "", "끝"]);
    host.merge(2);
    decide_all(&mut host.core, false, "거절");
    assert_eq!(lines(&host.core, Area::Body), ["앞", "성명", "끝"]);
}

/// 원문을 잃은 채 저장된 파일에는 본문에서 가리키지 않는 삭제 기록만 남는다. 그런 파일도 열리고, 남은 변경은
/// 검토할 수 있다.
#[test]
fn a_file_that_already_lost_the_deleted_text_still_opens() {
    let mut host = Host::new(Area::Body);
    host.erase();
    host.join(1);
    let tracking = host.core.document_mut().sections[0].paragraphs[0]
        .tracking
        .as_mut()
        .unwrap();
    tracking
        .items
        .retain(|at| !matches!(at.item, TrackedItem::Hidden(_)));
    for (format, mut opened) in reopened(&host.core) {
        assert_eq!(lines(&opened, Area::Body), ["앞", "끝"], "{format}");
        assert_eq!(
            tc::change_records(&opened.document().doc_info).count(),
            2,
            "{format}"
        );
        // 글을 잃은 기록은 되돌릴 자리가 없어 거절하고 문서를 그대로 둔다.
        assert!(opened.decide_text_change(1, false).is_err(), "{format}");
        assert_eq!(lines(&opened, Area::Body), ["앞", "끝"], "{format}");
        opened.decide_text_change(2, false).unwrap();
        assert_eq!(lines(&opened, Area::Body), ["앞", "", "끝"], "{format}");
        for (again, reopened) in reopened(&opened) {
            assert_eq!(
                lines(&reopened, Area::Body),
                ["앞", "", "끝"],
                "{format} {again}"
            );
        }
    }
}

/// 기록을 끄고 지운 원문까지 골라 지우면 기록만 남는다. 적용하면 글은 그대로이고 기록이 없어진다.
#[test]
fn a_change_whose_text_was_deleted_without_tracking_can_be_accepted() {
    let mut host = Host::new(Area::Body);
    host.erase();
    host.core.delete_range_native(0, 0, 0, 2, 1, None).unwrap();
    for (format, mut opened) in reopened(&host.core)
        .into_iter()
        .chain([("열린 문서", host.core)])
    {
        assert_eq!(lines(&opened, Area::Body), [""], "{format}");
        assert!(opened.has_hidden_review_text(), "{format}");
        assert!(opened.decide_text_change(1, false).is_err(), "{format}");
        decide_all(&mut opened, true, format);
        assert!(!opened.has_hidden_review_text(), "{format}");
        assert_eq!(lines(&opened, Area::Body), [""], "{format}");
    }
}

/// 지운 문단 끝과 숨은 원문이 같은 자리에 있을 때, 그 앞에 글을 넣거나 줄을 나누면 둘 다 뒤로 간다.
#[test]
fn deleted_paragraph_text_stays_behind_its_deleted_paragraph_end() {
    for split in [false, true] {
        let mut host = Host::new(Area::Body);
        host.erase();
        host.join(1);
        let rejected = if split {
            host.split(0);
            vec!["앞", "", "성명", "끝"]
        } else {
            host.append(0, "가");
            vec!["앞가", "성명", "끝"]
        };
        let mut core = host.core;
        for (format, mut opened) in reopened(&core) {
            let case = format!("split={split} {format}");
            decide_all(&mut opened, false, &case);
            assert_eq!(lines(&opened, Area::Body), rejected, "{case}");
        }
        decide_all(&mut core, false, "거절");
        assert_eq!(lines(&core, Area::Body), rejected, "split={split}");
        core.check_position_marks_native().unwrap();
    }
}

fn all_text(paragraphs: &[Paragraph]) -> String {
    let mut text = String::new();
    for p in paragraphs {
        text += &p.text;
        for control in &p.controls {
            if let Control::Table(table) = control {
                for cell in &table.cells {
                    text += &all_text(&cell.paragraphs);
                }
            }
        }
    }
    text
}

/// 숨은 `성명`이 보이지 않다가, 저장해 다시 연 문서와 열린 문서 모두에서 거절하면 한 번 돌아온다.
fn assert_deleted_name_returns(mut core: DocumentCore, case: &str) {
    let body = |core: &DocumentCore| all_text(&core.document().sections[0].paragraphs);
    assert!(!body(&core).contains("성명"), "{case}");
    core.check_position_marks_native().unwrap();
    for (format, mut opened) in reopened(&core) {
        assert!(!body(&opened).contains("성명"), "{case} {format}");
        decide_all(&mut opened, false, &format!("{case} {format}"));
        assert_eq!(body(&opened).matches("성명").count(), 1, "{case} {format}");
    }
    decide_all(&mut core, false, case);
    assert_eq!(body(&core).matches("성명").count(), 1, "{case}");
}

/// 글을 모두 지운 빈 줄에 표·개체를 넣으면 그 줄을 개체 문단으로 갈아 끼운다. 숨은 원문은 그 문단으로 옮긴다.
#[test]
fn objects_placed_on_a_deleted_line_keep_its_deleted_text() {
    let mut host = Host::new(Area::Body);
    host.erase();
    host.core.create_table_native(0, 1, 0, 1, 1).unwrap();
    assert_deleted_name_returns(host.core, "본문 표");

    // 구역·단 정의만 남은 첫 줄
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core.insert_text_native(0, 0, 0, "성명").unwrap();
    core.record_text_edit(0, 0, &[], 0, 2, "", AUTHOR, DATE, true)
        .unwrap();
    core.create_table_native(0, 0, 0, 1, 1).unwrap();
    assert_deleted_name_returns(core, "첫 줄 표");

    let mut host = Host::new(Area::Cell);
    host.erase();
    let (para, path) = host.place(1);
    host.core
        .create_table_in_cell_by_path_native(0, para, &path, 0, 1, 1, None, None, true)
        .unwrap();
    assert_deleted_name_returns(host.core, "칸 표");

    let mut host = Host::new(Area::Body);
    let table = host.core.create_table_native(0, 2, 1, 1, 1).unwrap();
    let (para, control) = (index(&table, "paraIdx"), index(&table, "controlIdx"));
    host.core
        .copy_control_native(0, para, &[], control)
        .unwrap();
    host.core
        .record_text_edit(0, 1, &[], 0, 2, "", AUTHOR, DATE, true)
        .unwrap();
    host.core.paste_control_native(0, 1, 0).unwrap();
    assert_deleted_name_returns(host.core, "개체 붙이기");

    let mut host = Host::new(Area::Body);
    host.erase();
    host.core
        .paste_html_native(0, 1, 0, "<table><tr><td>칸</td></tr></table>")
        .unwrap();
    assert_deleted_name_returns(host.core, "HTML 표 붙이기");
}

/// 글을 모두 지운 칸을 합치거나, 글을 모두 지운 줄을 사이에 둔 두 표를 붙여도 숨은 원문은 남는다.
#[test]
fn joining_cells_or_tables_keeps_the_deleted_text_between_them() {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    let table = core.create_table_native(0, 0, 0, 1, 2).unwrap();
    let (para, control) = (index(&table, "paraIdx"), index(&table, "controlIdx"));
    let path = [(control, 1, 0)];
    core.insert_text_in_cell_by_path(0, para, &path, 0, "성명")
        .unwrap();
    core.record_text_edit(0, para, &path, 0, 2, "", AUTHOR, DATE, true)
        .unwrap();
    core.merge_table_cells_native(0, para, control, 0, 0, 0, 1)
        .unwrap();
    assert_deleted_name_returns(core, "칸 합치기");

    let mut core = Host::new(Area::Body).core;
    core.create_table_native(0, 2, 0, 1, 1).unwrap();
    let front = core.create_table_native(0, 0, 1, 1, 1).unwrap();
    let (para, control) = (index(&front, "paraIdx"), index(&front, "controlIdx"));
    let name = core.document().sections[0]
        .paragraphs
        .iter()
        .position(|p| p.text == "성명")
        .unwrap();
    core.record_text_edit(0, name, &[], 0, 2, "", AUTHOR, DATE, true)
        .unwrap();
    core.merge_table_with_next_native(0, para, control).unwrap();
    assert_deleted_name_returns(core, "표 붙이기");
}

/// 여러 문단을 잇달아 지워 어느 차례로 합쳐도 원문이 제 문단으로 돌아온다.
#[test]
fn several_deleted_paragraphs_in_a_row_come_back_in_order() {
    for joins in [[2, 1], [1, 1]] {
        let mut host = Host::new(Area::Body);
        host.split(1);
        host.append(2, "주소");
        for at in [1, 2] {
            host.core
                .record_text_edit(0, at, &[], 0, 2, "", AUTHOR, DATE, true)
                .unwrap();
        }
        for at in joins {
            host.join(at);
        }
        let mut core = host.core;
        assert_eq!(lines(&core, Area::Body), ["앞", "끝"], "{joins:?}");
        for (format, mut opened) in reopened(&core) {
            let case = format!("{joins:?} {format}");
            decide_all(&mut opened, false, &case);
            assert_eq!(
                lines(&opened, Area::Body),
                ["앞", "성명", "주소", "끝"],
                "{case}"
            );
        }
        decide_all(&mut core, false, "거절");
        assert_eq!(lines(&core, Area::Body), ["앞", "성명", "주소", "끝"]);
    }
}

const AREAS: [Area; 5] = [
    Area::Body,
    Area::Cell,
    Area::Note,
    Area::Header,
    Area::TextBox,
];

/// 저장된 글자마다 그 글자를 지운 기록. 문단 끝은 `\n`이다.
type Deleted = Vec<(char, Option<u32>)>;

/// `앞|하나`부터 `끝|글`까지 앱처럼 골라 지운다. 글 셋과 문단 끝 둘이 기록 다섯으로 남는다.
fn deleted_across_paragraphs(area: Area) -> (Host, Deleted) {
    let mut host = Host::new(area);
    host.append(0, "하나");
    host.append(2, "글");
    for (at, from, count) in [(0, host.length(0) - 2, 2), (1, 0, 2), (2, 0, 1)] {
        let (para, path) = host.place(at);
        host.core
            .record_text_edit(0, para, &path, from, from + count, "", AUTHOR, DATE, true)
            .unwrap();
    }
    host.join(2);
    host.join(1);
    let stored = "앞하나\n성명\n끝글".chars();
    let rows = [0, 1, 1, 5, 2, 2, 4, 3, 0].map(|row| Some(row).filter(|&row| row > 0));
    (host, stored.zip(rows).collect())
}

fn visible(stored: &Deleted) -> Vec<String> {
    let text: String = stored
        .iter()
        .filter_map(|&(c, row)| row.is_none().then_some(c))
        .collect();
    text.split('\n').map(String::from).collect()
}

/// 여러 문단에 걸친 삭제에서 한 줄만 결정해도 나머지 삭제는 그대로이고, 화면과 두 형식의 파일이 같다.
#[test]
fn deciding_one_row_of_a_deletion_across_paragraphs_keeps_the_other_rows() {
    fn decide(core: &mut DocumentCore, stored: &mut Deleted, id: u32, accept: bool, case: &str) {
        core.decide_text_change(id, accept)
            .unwrap_or_else(|e| panic!("{case}: {e}"));
        stored.retain(|&(_, row)| !accept || row != Some(id));
        for (_, row) in stored {
            *row = row
                .filter(|&old| old != id)
                .map(|old| old - u32::from(old > id));
        }
    }
    let mut wrong = Vec::new();
    for area in AREAS {
        let (host, stored) = deleted_across_paragraphs(area);
        let saved = reopened(&host.core);
        for (source, mut core) in [("열린 문서", host.core)].into_iter().chain(saved) {
            let mut check = |core: &DocumentCore, stored: &Deleted, case: &str| {
                let want = visible(stored);
                let mut seen = vec![("화면", lines(core, area))];
                seen.extend(reopened(core).map(|(format, core)| (format, lines(&core, area))));
                for (place, got) in seen {
                    if got != want {
                        wrong.push(format!(
                            "{area:?} {source} {case} {place}: {got:?} != {want:?}"
                        ));
                    }
                }
            };
            check(&core, &stored, "지운 뒤");
            let start = core.save_snapshot_native();
            for first in 1..=5 {
                for accept in [true, false] {
                    core.restore_snapshot_native(start).unwrap();
                    let mut one = stored.clone();
                    let case = format!("{first}={accept}");
                    decide(&mut core, &mut one, first, accept, &case);
                    check(&core, &one, &case);
                    if area != Area::Body {
                        continue;
                    }
                    let middle = core.save_snapshot_native();
                    for second in 1..=4 {
                        for accept in [true, false] {
                            core.restore_snapshot_native(middle).unwrap();
                            let mut two = one.clone();
                            let case = format!("{case} {second}={accept}");
                            decide(&mut core, &mut two, second, accept, &case);
                            check(&core, &two, &case);
                        }
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}\n{}", wrong.len(), wrong.join("\n"));
}

/// 여러 문단을 골라 지운 자리에서 Enter를 누르면 새 줄이 생기고, 두 형식의 파일에도 그 줄이 있다.
#[test]
fn enter_after_deleting_across_paragraphs_starts_a_new_line() {
    for area in AREAS {
        for reopen in [None, Some(0), Some(1)] {
            let case = format!("{area:?} {reopen:?}");
            let (mut host, _) = deleted_across_paragraphs(area);
            if let Some(format) = reopen {
                let [hwp, hwpx] = reopened(&host.core);
                host.core = [hwp.1, hwpx.1].into_iter().nth(format).unwrap();
            }
            let caret = host.length(0) - 1;
            let (para, path) = host.place(0);
            assert!(
                host.core
                    .reverse_own_paragraph_boundary(0, para, &path, caret, false, AUTHOR)
                    .unwrap(),
                "{case}"
            );
            assert_eq!(lines(&host.core, area), ["앞", "글"], "{case}");
            for (format, mut opened) in reopened(&host.core) {
                assert_eq!(lines(&opened, area), ["앞", "글"], "{case} {format}");
                decide_all(&mut opened, false, &case);
                let rejected = ["앞하나", "성명", "끝글"];
                assert_eq!(lines(&opened, area), rejected, "{case} {format} 거절");
            }
            decide_all(&mut host.core, true, &case);
            assert_eq!(lines(&host.core, area), ["앞", "글"], "{case} 수락");
        }
    }
}

/// 여러 문단에 걸쳐 지운 자리에 맞닿거나 그 자리를 걸친 글도 지우고 바꿀 수 있다. 저장한 파일도 같고, 모두 거절하면
/// 처음 글로 돌아온다.
#[test]
fn text_next_to_a_deletion_across_paragraphs_can_be_deleted_and_replaced() {
    /// (이름, `앞|글`의 `|`부터 센 시작과 끝, 넣을 글, 보이는 글)
    type Edit = (&'static str, isize, isize, &'static str, &'static str);
    const EDITS: [Edit; 8] = [
        ("뒤 글자 지우기", 0, 1, "", "앞나"),
        ("뒤 글자 바꾸기", 0, 1, "새", "앞새나"),
        ("뒤 글 모두 지우기", 0, 2, "", "앞"),
        ("앞 글자 지우기", -1, 0, "", "글나"),
        ("앞 글자 바꾸기", -1, 0, "새", "새글나"),
        ("모두 지우기", -1, 2, "", ""),
        ("모두 바꾸기", -1, 2, "새", "새"),
        ("걸친 글 바꾸기", -1, 1, "새글", "새글나"),
    ];
    let mut wrong = Vec::new();
    for area in AREAS {
        // 다시 연 문서와 다른 검토자는 본문에서만 본다.
        let body = matches!(area, Area::Body);
        for author in [AUTHOR, "다른 검토자"]
            .into_iter()
            .take(1 + usize::from(body))
        {
            for opened in 0..if body { 3 } else { 1 } {
                for (name, from, to, text, want) in EDITS {
                    let mut host = Host::new(area);
                    host.append(0, "하나");
                    host.append(2, "글나");
                    for (at, from, count) in [(0, host.length(0) - 2, 2), (1, 0, 2), (2, 0, 1)] {
                        let (para, path) = host.place(at);
                        host.core
                            .record_text_edit(
                                0,
                                para,
                                &path,
                                from,
                                from + count,
                                "",
                                AUTHOR,
                                DATE,
                                true,
                            )
                            .unwrap();
                    }
                    host.join(2);
                    host.join(1);
                    if opened > 0 {
                        let mut files = reopened(&host.core).into_iter();
                        host.core = files.nth(opened - 1).unwrap().1;
                    }
                    let case = format!("{area:?} {author} {opened} {name}");
                    let seam = host.length(0) as isize - 2;
                    let (para, path) = host.place(0);
                    let (from, to) = ((seam + from) as usize, (seam + to) as usize);
                    let done = host
                        .core
                        .record_text_edit(0, para, &path, from, to, text, author, DATE, true);
                    if let Err(error) = done {
                        wrong.push(format!("{case}: {error}"));
                        continue;
                    }
                    let mut check = |core: &DocumentCore, want: &[&str], case: &str| {
                        let got = lines(core, area);
                        if got != want {
                            wrong.push(format!("{case}: {got:?} != {want:?}"));
                        }
                    };
                    check(&host.core, &[want], &case);
                    let files = reopened(&host.core);
                    for (format, mut core) in files.into_iter().chain([("화면", host.core)]) {
                        let case = format!("{case} {format}");
                        check(&core, &[want], &case);
                        let start = core.save_snapshot_native();
                        decide_all(&mut core, true, &case);
                        check(&core, &[want], &format!("{case} 수락"));
                        core.restore_snapshot_native(start).unwrap();
                        decide_all(&mut core, false, &case);
                        let before = ["앞하나", "성명", "끝글나"];
                        check(&core, &before, &format!("{case} 거절"));
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}\n{}", wrong.len(), wrong.join("\n"));
}

/// `성명` 문단의 영역 표지: (시작인가, 종류, 자리, 문단 끝까지 덮는가).
fn marks(core: &DocumentCore) -> Vec<(bool, u8, u32, bool)> {
    let Some(history) = &paragraphs(core, Area::Body)[1].tracking else {
        return vec![];
    };
    history
        .items
        .iter()
        .map(|at| match at.item {
            TrackedItem::Begin { kind, .. } => (true, kind, at.pos, false),
            TrackedItem::End { kind, paraend, .. } => (false, kind, at.pos, paraend),
            _ => panic!("{at:?}"),
        })
        .collect()
}

/// 문단 글과 끝을 함께 넣은 기록은 그 끝에서 Enter를 누르면 새 줄의 끝까지 덮고, Backspace로 되돌아온다.
#[test]
fn a_change_that_covers_a_paragraph_end_keeps_it_across_enter_and_backspace() {
    let mut host = Host::new(Area::Body);
    host.core
        .record_text_edit(0, 1, &[], 2, 2, "새", AUTHOR, DATE, true)
        .unwrap();
    let history = host.core.document_mut().sections[0].paragraphs[1]
        .tracking
        .as_mut()
        .unwrap();
    for at in &mut history.items {
        match &mut at.item {
            TrackedItem::Begin { .. } => at.pos = 0,
            TrackedItem::End { paraend, .. } => *paraend = true,
            _ => {}
        }
    }
    let covered = [(true, tc::INSERT, 0, false), (false, tc::INSERT, 3, true)];
    assert_eq!(marks(&host.core), covered);
    host.split(1);
    for (format, mut opened) in reopened(&host.core) {
        assert_eq!(lines(&opened, Area::Body), ["앞", "성명새", "", "끝"]);
        decide_all(&mut opened, false, format);
        assert_eq!(lines(&opened, Area::Body), ["앞", "", "끝"], "{format}");
    }
    host.merge(2);
    assert_eq!(marks(&host.core), covered);
    for (format, mut opened) in reopened(&host.core) {
        assert_eq!(marks(&opened), covered, "{format}");
        decide_all(&mut opened, false, format);
        assert_eq!(lines(&opened, Area::Body), ["앞", "끝"], "{format}");
    }
    decide_all(&mut host.core, false, "거절");
    assert_eq!(lines(&host.core, Area::Body), ["앞", "끝"]);
}

#[test]
fn a_paragraph_shape_change_follows_the_line_split_from_its_end() {
    let shape = |core: &DocumentCore, at: usize| paragraphs(core, Area::Body)[at].para_shape_id;
    let mut host = Host::new(Area::Body);
    let before = shape(&host.core, 1);
    host.core
        .apply_para_format_native(0, 1, r#"{"alignment":"center"}"#)
        .unwrap();
    let after = shape(&host.core, 1);
    assert_ne!(before, after);
    let row = serde_json::json!([{
        "kind": "ParaShape", "sectionIndex": 0, "paragraphIndex": 1,
        "charOffset": 0, "endCharOffset": 2,
        "previousShapeId": before, "currentShapeId": after,
    }]);
    host.core
        .record_format_changes_json(&row.to_string(), AUTHOR, DATE)
        .unwrap();
    let covered = marks(&host.core);
    assert_eq!(covered.last().unwrap(), &(false, tc::PARA_SHAPE, 2, true));
    host.split(1);
    for (format, mut opened) in reopened(&host.core) {
        assert_eq!(shape(&opened, 2), shape(&opened, 1), "{format}");
        decide_all(&mut opened, false, format);
        for at in [1, 2] {
            let align =
                opened.document().doc_info.para_shapes[usize::from(shape(&opened, at))].alignment;
            let own = host.core.document().doc_info.para_shapes[usize::from(before)].alignment;
            assert_eq!(align, own, "{format} {at}");
        }
    }
    host.merge(2);
    assert_eq!(marks(&host.core), covered);
    for (format, opened) in reopened(&host.core) {
        assert_eq!(marks(&opened), covered, "{format}");
    }
    decide_all(&mut host.core, false, "거절");
    assert_eq!(shape(&host.core, 1), before);
}

/// 쪽 모양을 유지하며 문서를 끼워 넣을 때, 글을 모두 지워 비어 보이는 구역을 버리지 않는다.
#[test]
fn an_imported_section_does_not_replace_a_section_with_deleted_text() {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core.insert_text_native(0, 0, 0, "성명").unwrap();
    core.record_text_edit(0, 0, &[], 0, 2, "", AUTHOR, DATE, true)
        .unwrap();
    let source = Host::new(Area::Body).core;
    core.import_section_layout_native(source.document(), 0, 0, true)
        .unwrap();
    assert_eq!(core.document().sections.len(), 2);
    decide_all(&mut core, false, "거절");
    let text = all_text(&core.document().sections[1].paragraphs);
    assert_eq!(text, "성명");
}

/// 줄 맨 앞에서 바꾼 글은 그 줄 앞에 다단 설정이나 구역을 나눠도, 다단 설정을 지워도 그 글에 남는다.
#[test]
fn a_change_at_the_start_of_a_line_stays_behind_a_new_column_or_section_definition() {
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Front {
        Columns,
        ColumnsAndBack,
        Section,
    }
    let body = |core: &DocumentCore| -> Vec<String> {
        core.document()
            .sections
            .iter()
            .flat_map(|section| &section.paragraphs)
            .map(|p| p.text.trim().to_string())
            .collect()
    };
    for front in [Front::Columns, Front::ColumnsAndBack, Front::Section] {
        // (고른 글자 수, 바꾼 글, 거절한 글, 적용한 글)
        for (count, typed, accepted) in [(0, "새", "새성명"), (1, "새", "새명"), (2, "", "")]
        {
            let mut host = Host::new(Area::Body);
            host.core
                .record_text_edit(0, 1, &[], 0, count, typed, AUTHOR, DATE, true)
                .unwrap();
            if front == Front::Section {
                host.core.split_section_native(0, 1, 0).unwrap();
            } else {
                let para = &mut host.core.document_mut().sections[0].paragraphs[1];
                let width = para.char_count;
                para.insert_leading_column_definition(ColumnDef {
                    column_count: 2,
                    same_width: true,
                    ..Default::default()
                });
                assert!(matches!(para.controls[0], Control::ColumnDef(_)));
                assert_eq!(para.char_count, width + 8);
                para.column_type = ColumnBreakType::MultiColumn;
                para.raw_break_type = 0x02;
                if front == Front::ColumnsAndBack {
                    assert_eq!(para.remove_leading_column_definitions(), 1);
                    assert_eq!(para.remove_leading_column_definitions(), 0);
                    assert_eq!(para.char_count, width);
                    assert!(para.controls.is_empty());
                    para.column_type = ColumnBreakType::None;
                    para.raw_break_type = 0;
                }
            }
            for (accept, middle) in [(false, "성명"), (true, accepted)] {
                for (format, mut opened) in reopened(&host.core) {
                    let case = format!("{front:?} {count}{typed} {format} 적용={accept}");
                    decide_all(&mut opened, accept, &case);
                    assert_eq!(body(&opened), ["앞", middle, "끝"], "{case}");
                }
            }
            let case = format!("{front:?} {count}{typed}");
            decide_all(&mut host.core, false, &case);
            assert_eq!(body(&host.core), ["앞", "성명", "끝"], "{case}");
            host.core.check_position_marks_native().unwrap();
        }
    }
}

/// 기록하며 붙인 문단을 거절하면 어느 순서로 처리해도 원래 문단의 모양이 돌아온다. 넣은 글을 먼저 거절해 앞 문단이
/// 비어도, 문단 끝을 거절할 때 뒤에 붙은 문단의 모양을 쓰지 않는다.
#[test]
fn rejecting_pasted_paragraphs_in_any_order_brings_the_paragraph_shape_back() {
    let shapes = |core: &DocumentCore, area: Area| -> Vec<_> {
        (paragraphs(core, area).iter())
            .map(|p| {
                let info = &core.document().doc_info;
                (
                    p.text.trim().to_string(),
                    info.para_shapes[usize::from(p.para_shape_id)].alignment,
                    p.char_shape_id_at(p.text.chars().count() - 1),
                )
            })
            .collect()
    };
    for area in AREAS {
        for count in [2, 3] {
            for shape_recorded in [false, true] {
                let mut host = Host::new(area);
                let original = shapes(&host.core, area);
                // 성명 → 가 ¶ 나 ¶ … 성명. 붙인 문단은 저마다 다른 모양이다.
                for at in 1..=count {
                    let (para, path) = host.place(at);
                    let mark = usize::from(at < count);
                    host.core
                        .record_text_edit(0, para, &path, 0, 0, "가", AUTHOR, DATE, true)
                        .unwrap();
                    if mark == 0 {
                        host.align(at, Alignment::Right);
                        break;
                    }
                    host.split_at(at, 1);
                    if at > 1 {
                        host.align(at, Alignment::Center);
                    }
                    host.core
                        .record_paragraph_boundary(0, para, &path, 1, None, AUTHOR, DATE)
                        .unwrap();
                }
                if shape_recorded && area == Area::Body {
                    // 첫 문단의 모양도 기록하며 바꿨다.
                    let before = paragraphs(&host.core, area)[1].para_shape_id;
                    host.core
                        .apply_para_format_native(0, 1, r#"{"alignment":"center"}"#)
                        .unwrap();
                    let row = serde_json::json!([{
                        "kind": "ParaShape", "sectionIndex": 0, "paragraphIndex": 1,
                        "charOffset": 0, "endCharOffset": 1,
                        "previousShapeId": before,
                        "currentShapeId": paragraphs(&host.core, area)[1].para_shape_id,
                    }]);
                    host.core
                        .record_format_changes_json(&row.to_string(), AUTHOR, DATE)
                        .unwrap();
                }
                let changes = tc::change_records(&host.core.document().doc_info).count() as u32;
                let forward: Vec<u32> = (1..=changes).collect();
                let backward: Vec<u32> = (1..=changes).rev().collect();
                // 글을 모두 먼저, 문단 끝을 나중에 거절하는 순서.
                let texts_first = {
                    let (texts, ends): (Vec<u32>, Vec<u32>) =
                        forward.iter().copied().partition(|id| id % 2 == 1);
                    [texts, ends].concat()
                };
                let open = host.core.save_snapshot_native();
                for order in [&forward, &backward, &texts_first] {
                    host.core.restore_snapshot_native(open).unwrap();
                    let mut files = reopened(&host.core);
                    for at in 0..3 {
                        let (format, core) = match files.get_mut(at) {
                            Some((format, core)) => (*format, core),
                            None => ("화면", &mut host.core),
                        };
                        let case = format!("{area:?} {count} {shape_recorded} {format} {order:?}");
                        for (done, &id) in order.iter().enumerate() {
                            // 처리한 기록은 목록에서 빠지고 뒤 기록의 번호가 당겨진다.
                            let gone = order[..done].iter().filter(|&&other| other < id).count();
                            core.decide_text_change(id - gone as u32, false)
                                .unwrap_or_else(|e| panic!("{case} id={id}: {e}"));
                        }
                        assert!(!tc::has_changes(&core.document().doc_info), "{case}");
                        assert_eq!(shapes(core, area), original, "{case}");
                    }
                }
            }
        }
    }
}

/// 한컴은 글과 문단 끝을 한 기록으로 지운다. 그 글만 지운 다른 사람의 기록은 문단 끝을 지우지 않았으므로, 한컴의
/// 기록을 거절하면 문단이 다시 나뉜다.
#[test]
fn one_deletion_of_text_and_the_paragraph_end_does_not_widen_another_deletion() {
    let mut host = Host::new(Area::Body);
    host.erase();
    host.join(2);
    let body = &mut host.core.document_mut().sections[0].paragraphs;
    let items = &mut body[1].tracking.as_mut().unwrap().items;
    // 문단 끝만 지운 기록(2)을 지운 글 앞에서 열어 글과 문단 끝을 함께 덮는다.
    let hidden = (items.iter())
        .position(|at| matches!(at.item, TrackedItem::Hidden(_)))
        .unwrap();
    assert!(matches!(
        items[hidden + 1].item,
        TrackedItem::Begin { change: 2, .. }
    ));
    items.swap(hidden, hidden + 1);
    for (id, want) in [(2, vec!["앞", "", "끝"]), (1, vec!["앞", "끝"])] {
        for (format, mut core) in reopened(&host.core) {
            assert_eq!(lines(&core, Area::Body), ["앞", "끝"], "{format}");
            core.decide_text_change(id, false).unwrap();
            assert_eq!(lines(&core, Area::Body), want, "{format} {id}");
        }
    }
}

/// 서식 변경을 기록한 문단의 끝도 지울 수 있다. 서식 기록은 남아, 모두 거절하면 처음 서식으로 돌아온다.
#[test]
fn a_paragraph_end_with_a_recorded_format_change_can_be_deleted() {
    let state = |core: &DocumentCore| -> Vec<_> {
        let info = &core.document().doc_info;
        (paragraphs(core, Area::Body).iter())
            .map(|p| {
                let bold: Vec<bool> = (0..p.text.chars().count())
                    .map(|at| info.char_shapes[p.char_shape_id_at(at).unwrap() as usize].bold)
                    .collect();
                let shape = &info.para_shapes[usize::from(p.para_shape_id)];
                (p.text.clone(), shape.alignment, bold)
            })
            .collect()
    };
    for kind in ["ParaShape", "CharShape"] {
        // 문단 끝이 내가 방금 넣은 것이면 되돌리고, 원래 있던 것이면 삭제로 기록한다.
        for own_end in [false, true] {
            let mut host = Host::new(Area::Body);
            if own_end {
                host.merge(2);
            }
            let original = state(&host.core);
            if own_end {
                host.split_at(1, 2);
                host.core
                    .record_paragraph_boundary(0, 1, &[], 2, None, AUTHOR, DATE)
                    .unwrap();
            }
            let shape = |core: &DocumentCore| {
                let p = &paragraphs(core, Area::Body)[1];
                match kind {
                    "ParaShape" => u32::from(p.para_shape_id),
                    _ => p.char_shape_id_at(0).unwrap(),
                }
            };
            let before = shape(&host.core);
            if kind == "ParaShape" {
                let center = r#"{"alignment":"center"}"#;
                host.core.apply_para_format_native(0, 1, center)
            } else {
                host.core
                    .apply_char_format_native(0, 1, 0, 2, r#"{"bold":true}"#)
            }
            .unwrap();
            let row = serde_json::json!([{
                "kind": kind, "sectionIndex": 0, "paragraphIndex": 1,
                "charOffset": 0, "endCharOffset": 2,
                "previousShapeId": before, "currentShapeId": shape(&host.core),
            }]);
            host.core
                .record_format_changes_json(&row.to_string(), AUTHOR, DATE)
                .unwrap();
            let reversed = host
                .core
                .reverse_own_paragraph_boundary(0, 1, &[], 2, true, AUTHOR)
                .unwrap();
            assert_eq!(reversed, own_end, "{kind}");
            if !reversed {
                host.join(2);
            }
            assert_eq!(lines(&host.core, Area::Body), ["앞", "성명끝"], "{kind}");
            let edited = state(&host.core);
            for (format, opened) in reopened(&host.core) {
                assert_eq!(state(&opened), edited, "{kind} {own_end} {format}");
                for forward in [false, true] {
                    let mut core =
                        DocumentCore::from_bytes(&opened.export_hwp_native().unwrap()).unwrap();
                    let case = format!("{kind} {own_end} {format} {forward}");
                    if forward && !own_end {
                        core.decide_text_change(1, false)
                            .unwrap_or_else(|e| panic!("{case}: {e}"));
                    }
                    decide_all(&mut core, false, &case);
                    assert_eq!(state(&core), original, "{case}");
                }
            }
            decide_all(&mut host.core, false, kind);
            assert_eq!(state(&host.core), original, "{kind} {own_end}");
        }
    }
}

/// 넣은 글을 다른 사람이 지우고 그 줄의 끝도 따로 지웠다. 넣은 글을 거절하면 그 글만 지운 기록도 함께 사라진다.
/// 남으면 검토 창에 아무것도 바꾸지 않는 줄이 보인다.
#[test]
fn a_deletion_of_rejected_text_does_not_leave_an_empty_row_beside_a_deleted_end() {
    for line in ["", "성명"] {
        let mut host = Host::new(Area::Body);
        if line.is_empty() {
            host.core.delete_text_native(0, 1, 0, 2).unwrap();
        }
        let at = line.chars().count();
        host.core
            .record_text_edit(0, 1, &[], at, at, "넣은", "가", DATE, true)
            .unwrap();
        host.core
            .record_text_edit(0, 1, &[], at, at + 2, "", AUTHOR, DATE, true)
            .unwrap();
        host.join(2);
        let files = reopened(&host.core);
        for (format, mut core) in [("화면", host.core)].into_iter().chain(files) {
            let case = format!("{line:?} {format}");
            core.decide_text_change(1, false).unwrap();
            let left = tc::change_records(&core.document().doc_info).count();
            assert_eq!(left, 1, "{case}");
            core.decide_text_change(1, false).unwrap();
            assert_eq!(lines(&core, Area::Body), ["앞", line, "끝"], "{case}");
            assert!(!tc::has_changes(&core.document().doc_info), "{case}");
        }
    }
}
