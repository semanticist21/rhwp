//! 측정, 쪽 나누기, 그리기는 문서를 읽기만 한다. 편집 명령이 끝난 문서는 쪽을 나눠도 그대로이고, 모두 다시 나눠도
//! 같은 쪽이 나온다. 조판이 문서에 제 결과를 적으면 다음 조판이 그 값을 원본으로 읽어, 쪽을 나눌 때마다 문서가
//! 달라지고 표 높이가 끝없이 자란다.
//! 표지(`marks`)는 디버그 출력에 값이 나오지 않아 여기서 견주지 못한다.
//! 주석 갱신: 2026-12-30 KST(+09:00).
#![cfg(not(target_arch = "wasm32"))]

use std::collections::hash_map::DefaultHasher;
use std::collections::BTreeMap;
use std::fmt::{Debug, Write};
use std::hash::Hasher;

use rhwp::document_core::DocumentCore;
use rhwp::error::HwpError;
use rhwp::model::control::Control;
use rhwp::model::document::Document;
use rhwp::model::paragraph::Paragraph;

/// 디버그 출력을 `형.필드`별로 나눠 센 다이제스트. 달라진 필드의 이름을 알려 준다.
#[derive(Default)]
struct Fields {
    line: String,
    owners: Vec<String>,
    field: String,
    hashes: BTreeMap<String, DefaultHasher>,
}

impl Write for Fields {
    fn write_str(&mut self, text: &str) -> std::fmt::Result {
        for piece in text.split_inclusive('\n') {
            self.line.push_str(piece);
            if piece.ends_with('\n') {
                self.end_line();
            }
        }
        Ok(())
    }
}

impl Fields {
    fn of(value: &impl Debug) -> Self {
        let mut out = Self::default();
        writeln!(out, "{value:#?}").expect("디버그 출력");
        out
    }

    fn end_line(&mut self) {
        let line = std::mem::take(&mut self.line);
        let line = line.trim();
        if let Some((name, _)) = line.split_once(": ") {
            let owner = self.owners.last().map_or("", String::as_str);
            self.field = format!("{owner}.{name}");
        }
        self.add(line);
        if let Some(opened) = line.strip_suffix(" {") {
            let name = opened.rsplit(' ').next().unwrap_or(opened);
            self.owners.push(name.to_string());
        } else if line.starts_with('}') {
            self.owners.pop();
        }
    }

    fn add(&mut self, value: &str) {
        let hash = self.hashes.entry(self.field.clone()).or_default();
        hash.write(value.as_bytes());
        hash.write_u8(0);
    }
}

/// 문서를 구역 정의와 본문 문단마다 나눈 다이제스트. 불러온 원본 바이트(`raw_stream`)는 조판이 읽지 않아 뺀다.
type Model = Vec<(String, Fields)>;

fn model(doc: &Document) -> Model {
    fn markers(paragraphs: &[Paragraph], out: &mut Fields) {
        out.field = "Paragraph.numbering_marker".into();
        for para in paragraphs {
            out.add(para.numbering_marker.text().unwrap_or("-"));
            for control in &para.controls {
                if let Control::Table(table) = control {
                    for cell in &table.cells {
                        markers(&cell.paragraphs, out);
                    }
                }
            }
        }
    }
    let mut out = vec![("문서".to_string(), Fields::of(&doc.doc_properties))];
    for (index, section) in doc.sections.iter().enumerate() {
        out.push((
            format!("s{index}"),
            Fields::of(&(&section.section_def, &section.trailing_lists)),
        ));
        for (at, para) in section.paragraphs.iter().enumerate() {
            let mut fields = Fields::of(para);
            markers(std::slice::from_ref(para), &mut fields);
            out.push((format!("s{index}p{at}"), fields));
        }
    }
    out
}

/// 그린 쪽마다의 다이제스트.
fn pages(doc: &DocumentCore) -> Model {
    (0..doc.page_count())
        .map(|page| {
            let tree = doc.build_page_render_tree(page).expect("쪽");
            (format!("{}쪽", page + 1), Fields::of(&tree.root))
        })
        .collect()
}

/// 달라진 필드와 그 자리. 같으면 비어 있다.
fn changed(before: &Model, after: &Model) -> BTreeMap<String, Vec<String>> {
    let mut out = BTreeMap::<String, Vec<String>>::new();
    if before.len() != after.len() {
        let count = format!("{} -> {}", before.len(), after.len());
        out.entry("개수".into()).or_default().push(count);
    }
    for ((at, before), (_, after)) in before.iter().zip(after) {
        let hash = |fields: &Fields, name| fields.hashes.get(name).map(DefaultHasher::finish);
        for name in before.hashes.keys().chain(after.hashes.keys()) {
            if hash(before, name) != hash(after, name) {
                let places = out.entry(name.clone()).or_default();
                if places.last() != Some(at) {
                    places.push(at.clone());
                }
            }
        }
    }
    out
}

struct Random(u32);

impl Random {
    fn below(&mut self, end: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 as usize % end.max(1)
    }
}

const PNG: [u8; 65] = [
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0A, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0x00, 0x01, 0x00, 0x00,
    0x05, 0x00, 0x01, 0x0D, 0x0A, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60,
    0x82,
];

type Path = Vec<(usize, usize, usize)>;

/// 칸 문단마다의 (구역, 본문 문단, 칸 경로).
fn cells(doc: &Document) -> Vec<(usize, usize, Path)> {
    fn walk(
        at: (usize, usize),
        path: &Path,
        para: &Paragraph,
        out: &mut Vec<(usize, usize, Path)>,
    ) {
        for (control_idx, control) in para.controls.iter().enumerate() {
            let Control::Table(table) = control else {
                continue;
            };
            for (cell_idx, cell) in table.cells.iter().enumerate() {
                for (para_idx, para) in cell.paragraphs.iter().enumerate() {
                    let mut here = path.clone();
                    here.push((control_idx, cell_idx, para_idx));
                    out.push((at.0, at.1, here.clone()));
                    walk(at, &here, para, out);
                }
            }
        }
    }
    let mut out = Vec::new();
    for (section_idx, section) in doc.sections.iter().enumerate() {
        for (para_idx, para) in section.paragraphs.iter().enumerate() {
            walk((section_idx, para_idx), &Vec::new(), para, &mut out);
        }
    }
    out
}

/// 무작위 편집 하나를 하고 그 이름과 결과를 돌려준다. 명령이 거절한 편집은 문서를 바꾸지 않은 것으로 본다.
fn edit(doc: &mut DocumentCore, random: &mut Random) -> (String, Result<String, HwpError>) {
    let cells = cells(doc.document());
    let kind = if cells.is_empty() {
        random.below(2)
    } else {
        random.below(11)
    };
    if kind < 2 {
        let section = random.below(doc.document().sections.len());
        let para = random.below(doc.document().sections[section].paragraphs.len());
        let at = format!("s{section}p{para}");
        return if kind == 0 {
            let done = doc.insert_text_native(section, para, 0, &"가나다 라마바 ".repeat(12));
            (format!("본문 글 {at}"), done)
        } else {
            let done = doc.split_paragraph_native(section, para, 0, None);
            (format!("본문 엔터 {at}"), done)
        };
    }
    let (section, para, path) = cells[random.below(cells.len())].clone();
    let (control, cell, _) = path[0];
    let Control::Table(table) =
        &doc.document().sections[section].paragraphs[para].controls[control]
    else {
        unreachable!("칸 경로는 표에서 시작한다");
    };
    let (row, col) = (table.cells[cell].row, table.cells[cell].col);
    let (rows, cols) = (table.row_count, table.col_count);
    let below = |random: &mut Random, end: u16| random.below(usize::from(end)) as u16;
    let (name, done) = match kind {
        2 => (
            "칸 글",
            doc.insert_text_in_cell_by_path(section, para, &path, 0, &"가나다 라마바 ".repeat(6)),
        ),
        3 | 4 => (
            "칸 엔터",
            doc.split_paragraph_in_cell_by_path(section, para, &path, 0, None),
        ),
        5 | 6 => {
            let height = [2000, 6000, 20000][random.below(3)] + random.below(3000) as u32;
            let done = doc.insert_picture_in_cell_native(
                section, para, 0, &path, &PNG, 5000, height, 1, 1, "png", "", None, None,
            );
            ("칸 그림", done)
        }
        7 => {
            let (last_row, last_col) = (
                (row + below(random, 3)).min(rows - 1),
                (col + below(random, 3)).min(cols - 1),
            );
            let done =
                doc.merge_table_cells_native(section, para, control, row, col, last_row, last_col);
            ("칸 합치기", done)
        }
        8 => (
            "칸 나누기",
            doc.split_table_cell_native(section, para, control, row, col),
        ),
        9 if random.below(2) == 0 => (
            "줄 넣기",
            doc.insert_table_row_native(section, para, control, row, true),
        ),
        9 => (
            "줄 지우기",
            doc.delete_table_row_native(section, para, control, row),
        ),
        _ if random.below(2) == 0 => (
            "칸 넣기",
            doc.insert_table_column_native(section, para, control, col, true),
        ),
        _ => (
            "칸 지우기",
            doc.delete_table_column_native(section, para, control, col),
        ),
    };
    (format!("{name} s{section}p{para} {path:?}"), done)
}

/// 편집을 이어 하며 조판이 문서나 쪽을 바꾼 곳을 모은다. 한 줄이 `한 일 | 때 | 필드: 자리`다.
pub fn run(doc: &mut DocumentCore, seed: u32, steps: usize) -> Vec<String> {
    let mut random = Random((seed + 1).wrapping_mul(0x9E37_79B9));
    let mut found = Vec::new();
    let mut undo = Vec::new();
    let mut note = |name: &str, when: &str, before: &Model, after: &Model| {
        for (field, places) in changed(before, after) {
            let shown = places[..places.len().min(4)].join(" ");
            found.push(format!(
                "{name} | {when} | {field}: {} {shown}",
                places.len()
            ));
        }
    };
    for _ in 0..steps {
        let name = if !undo.is_empty() && random.below(8) == 0 {
            let (id, kept) = undo.pop().expect("되돌릴 곳");
            doc.restore_snapshot_native(id).expect("되돌리기");
            note(
                "되돌리기",
                "첫 쪽 나눔이 바꾼 문서",
                &kept,
                &model(doc.document()),
            );
            "되돌리기".to_string()
        } else {
            let id = doc.save_snapshot_native();
            let kept = model(doc.document());
            // 묶음 편집은 쪽 나누기를 끝으로 미룬다. 그 앞뒤 문서를 견준다.
            doc.begin_batch_native().expect("묶음 시작");
            let (name, done) = edit(doc, &mut random);
            // 미뤄 둔 칸 서식의 줄 자리와 표 높이는 편집의 몫이다.
            doc.document_mut();
            doc.settle_tables();
            let edited = model(doc.document());
            doc.end_batch_native().expect("묶음 끝");
            note(
                &name,
                "첫 쪽 나눔이 바꾼 문서",
                &edited,
                &model(doc.document()),
            );
            if done.is_err() {
                continue;
            }
            undo.push((id, kept));
            name
        };
        let (document, drawn) = (model(doc.document()), pages(doc));
        doc.repaginate_all_native();
        note(
            &name,
            "다시 나눔이 바꾼 문서",
            &document,
            &model(doc.document()),
        );
        note(&name, "다시 나눔이 바꾼 쪽", &drawn, &pages(doc));
    }
    let (id, document, drawn) = (
        doc.save_snapshot_native(),
        model(doc.document()),
        pages(doc),
    );
    doc.restore_snapshot_native(id).expect("처음부터 다시");
    note(
        "끝",
        "처음부터 다시 짠 문서",
        &document,
        &model(doc.document()),
    );
    note("끝", "처음부터 다시 짠 쪽", &drawn, &pages(doc));
    found
}

fn assert_only_read(mut doc: DocumentCore, seed: u32) {
    let found = run(&mut doc, seed, 8);
    assert!(found.is_empty(), "{}곳\n{}", found.len(), found.join("\n"));
}

fn sample(path: &str) -> DocumentCore {
    DocumentCore::from_bytes(&std::fs::read(path).expect("샘플")).expect("열기")
}

/// 새 문서의 표. 저장해 다시 열어 저장 조판을 갖춘다.
fn table(inline: bool) -> DocumentCore {
    let mut doc = DocumentCore::new_empty();
    doc.create_blank_document_native().expect("새 문서");
    doc.create_table_ex_native(0, 0, 0, 5, 3, inline, None, Some(&[1282; 5]))
        .expect("표");
    DocumentCore::from_bytes(&doc.export_hwpx_native().expect("HWPX 저장")).expect("열기")
}

#[test]
fn paging_an_edited_inline_table_only_reads_the_document() {
    assert_only_read(table(true), 0);
}

#[test]
fn paging_an_edited_floating_table_only_reads_the_document() {
    assert_only_read(table(false), 1);
}

#[test]
fn paging_an_edited_hwp5_form_only_reads_the_document() {
    assert_only_read(sample("samples/issue5916/05434_vehicle_log_form.hwp"), 2);
}

#[test]
fn paging_an_edited_hwp3_document_only_reads_the_document() {
    assert_only_read(sample("samples/hwp3-table-cell-overlap.hwp"), 3);
}

#[test]
fn drawing_a_page_twice_gives_the_same_digest() {
    // 다이제스트가 해시 순서처럼 실행마다 다른 값을 담으면 위 검사가 헛되이 실패한다.
    let doc = sample("samples/issue5916/05434_vehicle_log_form.hwp");
    let again = sample("samples/issue5916/05434_vehicle_log_form.hwp");
    assert!(changed(&model(doc.document()), &model(again.document())).is_empty());
    assert!(changed(&pages(&doc), &pages(&again)).is_empty());
}
