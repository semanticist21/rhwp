"""ej_probe.rs.py <저장소>: 탐침 예제를 저장소에 써 넣고 Cargo.toml에 등록한다."""
import sys
repo = sys.argv[1]
open(repo + "/ej_probe.rs", "w").write(r'''
use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use std::hash::{Hash, Hasher};
use std::panic::{catch_unwind, AssertUnwindSafe};
type E = Box<dyn std::error::Error>;
fn h(s: &str) -> String {
    let mut d = std::collections::hash_map::DefaultHasher::new();
    s.hash(&mut d);
    format!("{:08x}", d.finish() as u32)
}
/// 첫 본문 표(칸이 둘 이상)와 첫 글 문단.
fn spots(c: &DocumentCore) -> (Option<(usize, usize, usize)>, Option<(usize, usize)>) {
    let (mut table, mut text) = (None, None);
    for (s, sec) in c.document().sections.iter().enumerate() {
        for (p, para) in sec.paragraphs.iter().enumerate() {
            for (k, ctl) in para.controls.iter().enumerate() {
                if let Control::Table(t) = ctl {
                    if table.is_none() && t.cells.len() > 1 { table = Some((s, p, k)); }
                }
            }
            if text.is_none() && para.controls.is_empty() && para.text.trim().chars().count() > 5 { text = Some((s, p)); }
        }
    }
    (table, text)
}
fn sig(c: &DocumentCore, from: u32, n: u32) -> Vec<String> {
    let count = c.page_count();
    let mut out = vec![format!("n{count}")];
    for p in from..from.saturating_add(n).min(count) {
        let t = c.extract_page_text_native(p).unwrap_or_else(|e| format!("err {e}"));
        let v = c.render_page_svg_native(p).unwrap_or_else(|e| format!("err {e}"));
        out.push(format!("{}:{}", h(&t), h(&v)));
    }
    out
}
fn edit(c: &mut DocumentCore, op: &str) -> Result<Option<(usize, usize)>, E> {
    let (table, text) = spots(c);
    let word = "가나다라 마바사 ";
    Ok(match op {
        "insrow" | "inscol" | "delrow" | "split" | "cell" | "enter" => {
            let Some((s, p, k)) = table else { return Ok(None) };
            match op {
                "insrow" => { c.insert_table_row_native(s, p, k, 0, true)?; }
                "inscol" => { c.insert_table_column_native(s, p, k, 0, true)?; }
                "delrow" => { c.delete_table_row_native(s, p, k, 0)?; }
                "split" => { c.split_table_cell_into_native(s, p, k, 0, 0, 2, 2, false, false)?; }
                "cell" => { c.insert_text_in_cell_native(s, p, k, 0, 0, 0, word)?; }
                _ => { c.split_paragraph_in_cell_native(s, p, k, 0, 0, 0, None)?; }
            }
            Some((s, p))
        }
        "type" | "para" => {
            let Some((s, p)) = text else { return Ok(None) };
            if op == "type" { c.insert_text_native(s, p, 0, word)?; } else { c.split_paragraph_native(s, p, 2, None)?; }
            Some((s, p))
        }
        _ => None,
    })
}
fn run(bytes: &[u8], op: &str, n: u32) -> Result<Option<String>, E> {
    let mut c = DocumentCore::from_bytes(bytes)?;
    let (table, text) = spots(&c);
    let Some((s, p)) = (if matches!(op, "type" | "para") { text } else { table.map(|t| (t.0, t.1)) }) else { return Ok(None) };
    let from = c.find_pages_for_paragraph(s, p)?.first().copied().unwrap_or(0);
    let open = sig(&c, from, n);
    let id = c.save_snapshot_native();
    if edit(&mut c, op)?.is_none() { return Ok(None) }
    let live = sig(&c, from, n);
    let hwpx = rhwp::parser::detect_format(bytes) == rhwp::parser::FileFormat::Hwpx;
    let saved = if hwpx { c.export_hwpx_native()? } else { c.export_hwp_native()? };
    let again = sig(&DocumentCore::from_bytes(&saved)?, from, n);
    c.restore_snapshot_native(id)?;
    let undone = sig(&c, from, n);
    Ok(Some(format!("{}|{}|{}|{}", open.join(","), live.join(","), again.join(","), undone.join(","))))
}
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let bytes = std::fs::read(&a[2]).expect("문서");
    std::panic::set_hook(Box::new(|_| {}));
    if a[1] == "svg" {
        // svg <문서> <편집> <쪽>: 편집 뒤 그 쪽의 SVG.
        let mut c = DocumentCore::from_bytes(&bytes).expect("열기");
        edit(&mut c, &a[3]).expect("편집");
        print!("{}", c.render_page_svg_native(a[4].parse().unwrap()).unwrap());
        return;
    }
    if a[1] == "dump" {
        // dump <문서> <편집> <쪽 수> <폴더 앞머리>: 편집한 자리부터 화면(live)과 저장해 다시 연(again) 쪽의 SVG를 쓴다.
        let mut c = DocumentCore::from_bytes(&bytes).expect("열기");
        let (table, text) = spots(&c);
        let (s, p) = if matches!(a[3].as_str(), "type" | "para") { text.unwrap() } else { table.map(|t| (t.0, t.1)).unwrap() };
        let from = c.find_pages_for_paragraph(s, p).unwrap().first().copied().unwrap_or(0);
        edit(&mut c, &a[3]).expect("편집");
        let hwpx = rhwp::parser::detect_format(&bytes) == rhwp::parser::FileFormat::Hwpx;
        let saved = if hwpx { c.export_hwpx_native().unwrap() } else { c.export_hwp_native().unwrap() };
        let again = DocumentCore::from_bytes(&saved).expect("다시 열기");
        for (name, d) in [("live", &c), ("again", &again)] {
            println!("{name} n{}", d.page_count());
            for q in from..(from + a[4].parse::<u32>().unwrap()).min(d.page_count()) {
                std::fs::write(format!("{}-{name}-{}.svg", a[5], q + 1), d.render_page_svg_native(q).unwrap()).unwrap();
            }
        }
        return;
    }
    if a[1] == "pages" {
        // pages <문서> <폴더 앞머리> <쪽,쪽>: 고치지 않은 쪽의 SVG를 `앞머리-쪽.svg`로 쓴다(쪽은 1부터).
        let c = DocumentCore::from_bytes(&bytes).expect("열기");
        for p in a[4].split(',') {
            let v = c.render_page_svg_native(p.parse::<u32>().unwrap() - 1).unwrap();
            std::fs::write(format!("{}-{p}.svg", a[3]), v).unwrap();
        }
        return;
    }
    if a[1] == "open" || a[1] == "text" {
        // open <문서>: 쪽마다 글과 그림의 해시. text <문서>: 쪽마다 글, 쪽 사이는 폼피드.
        let r = catch_unwind(AssertUnwindSafe(|| -> Result<String, E> {
            let c = DocumentCore::from_bytes(&bytes)?;
            Ok(if a[1] == "open" { sig(&c, 0, u32::MAX).join("\t") } else {
                (0..c.page_count()).map(|p| c.extract_page_text_native(p).unwrap_or_default()).collect::<Vec<_>>().join("\u{c}")
            })
        }));
        match r {
            Ok(Ok(v)) => println!("{v}"),
            Ok(Err(e)) => println!("E {}", e.to_string().replace(['\n', '\t'], " ")),
            Err(_) => println!("PANIC"),
        }
        return;
    }
    let ops: &[&str] = &["insrow", "delrow", "inscol", "split", "cell", "enter", "type", "para"];
    for op in ops.iter().filter(|op| a[1] == "all" || a[1].split(',').any(|x| x == **op)) {
        let r = catch_unwind(AssertUnwindSafe(|| run(&bytes, op, a[3].parse().unwrap())));
        let line = match r {
            Ok(Ok(Some(v))) => v,
            Ok(Ok(None)) => continue,
            Ok(Err(e)) => format!("E {}", e.to_string().replace(['\n', '\t'], " ")),
            Err(_) => "PANIC".into(),
        };
        println!("{op}\t{line}");
    }
}
''')
toml = open(repo + "/Cargo.toml").read()
open(repo + "/Cargo.toml", "w").write(toml + '\n[[example]]\nname = "ej_probe"\npath = "ej_probe.rs"\n')
