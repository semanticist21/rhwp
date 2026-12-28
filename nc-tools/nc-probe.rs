//! nc-probe <할 일> ...: 중첩 표의 행이 어느 쪽에 그려지는지 적는다.
use rhwp::model::control::Control;
use rhwp::model::table::Table;
use rhwp::wasm_api::HwpDocument;
use rhwp::renderer::render_tree::{RenderNode, RenderNodeType};
use serde_json::Value;
use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};

const S: &str = "한글 문단의 쪽 배치를 확인합니다. ";

fn open(f: &str) -> HwpDocument {
    HwpDocument::new(&std::fs::read(f).expect("읽기")).expect("열기")
}
fn drawing(d: &HwpDocument, text: &str) -> Vec<(u32, i64)> {
    let mut v = vec![];
    for p in 0..d.page_count() {
        let l: Value = serde_json::from_str(&d.get_page_text_layout(p).unwrap()).unwrap();
        for r in l["runs"].as_array().unwrap() {
            if r["text"] == text {
                v.push((p + 1, r["y"].as_f64().unwrap_or(0.0).round() as i64));
            }
        }
    }
    v
}
fn state(d: HwpDocument, how: &str) -> HwpDocument {
    match how {
        "hwp" => HwpDocument::new(&d.export_hwp_native().unwrap()).unwrap(),
        "hwpx" => HwpDocument::new(&d.export_hwpx_native().unwrap()).unwrap(),
        _ => d,
    }
}
fn typed(f: &str, cell: usize, para: usize, rep: usize) -> HwpDocument {
    let mut d = open(f);
    if rep > 0 {
        d.insert_text_in_cell_by_path(0, 1, &[(0, 2, 0), (1, cell, para)], 0, &S.repeat(rep)).expect("입력");
    }
    d
}
fn dump_table(t: &Table, depth: usize) {
    let pad = "  ".repeat(depth);
    println!(
        "{pad}표 {}x{} 간격{} 높이{} 너비{} 나눔{:?} 여백{:?} 바깥{}/{} tac{} wrap{:?} 상대{:?} 자리{} 문서따라{}",
        t.row_count, t.col_count, t.cell_spacing, t.common.height, t.common.width, t.layout_page_break(), t.padding,
        t.outer_margin_top, t.outer_margin_bottom, t.common.treat_as_char, t.common.text_wrap, t.common.vert_rel_to, t.common.vertical_offset, t.common.flow_with_text
    );
    for (i, c) in t.cells.iter().enumerate() {
        println!("{pad} 칸{i} r{} c{} {}x{} h{} pad{:?} {:?}", c.row, c.col, c.row_span, c.col_span, c.height, c.effective_padding(&t.padding), c.vertical_align);
        for (k, p) in c.paragraphs.iter().enumerate() {
            let segs: Vec<_> = p.line_segs.iter().take(6).map(|s| (s.vertical_pos, s.line_height, s.line_spacing)).collect();
            println!("{pad}   문단{k} 줄{} {segs:?} 개체{} {}", p.line_segs.len(), p.controls.len(), p.text.chars().take(18).collect::<String>());
            for x in &p.controls {
                if let Control::Table(n) = x { dump_table(n, depth + 2); }
            }
        }
    }
}

type Path = Vec<(usize, usize, usize)>;
type Key = (usize, usize, Path);
struct Nest { sec: usize, para: usize, path: Path, ctrl: usize, rows: usize, cells: Vec<bool> }

fn texts(d: &HwpDocument) -> (BTreeMap<Key, String>, Vec<Nest>) {
    fn walk(t: &Table, sec: usize, para: usize, path: &Path, ctrl: usize, m: &mut BTreeMap<Key, String>, n: &mut Vec<Nest>) {
        if !path.is_empty() {
            n.push(Nest { sec, para, path: path.clone(), ctrl, rows: t.row_count as usize, cells: t.cells.iter().map(|c| c.row_span > 1).collect() });
        }
        for (i, c) in t.cells.iter().enumerate() {
            for (k, p) in c.paragraphs.iter().enumerate() {
                let mut q = path.clone();
                q.push((ctrl, i, k));
                if q.len() > 1 { m.insert((sec, para, q.clone()), p.text.clone()); }
                for (x, y) in p.controls.iter().enumerate() {
                    if let Control::Table(t) = y { walk(t, sec, para, &q, x, m, n); }
                }
            }
        }
    }
    let (mut m, mut n) = (BTreeMap::new(), vec![]);
    for (s, sec) in d.document().sections.iter().enumerate() {
        for (p, para) in sec.paragraphs.iter().enumerate() {
            for (x, y) in para.controls.iter().enumerate() {
                if let Control::Table(t) = y { walk(t, s, p, &vec![], x, &mut m, &mut n); }
            }
        }
    }
    (m, n)
}
struct Run { key: Key, at: usize, text: String, page: u32, b: [f64; 4], seen: bool }
// shift: 칸 깊이마다 조각이 잘라 낸 앞 문단 수. fba3b8d3e는 조각 안 번호를 적으므로 NC_LOCAL=1로 돌린다.
fn runs(node: &RenderNode, page: u32, clip: [f64; 4], shift: &[usize], out: &mut Vec<Run>) {
    let mut own = shift.to_vec();
    if let RenderNodeType::TableCell(c) = &node.node_type { own.push(if std::env::var("NC_LOCAL").is_ok() { c.model_para_range.map_or(0, |r| r.0) } else { 0 }); }
    let shift = &own[..];
    let b = [node.bbox.x, node.bbox.y, node.bbox.x + node.bbox.width, node.bbox.y + node.bbox.height];
    let mut clip = clip;
    match &node.node_type {
        RenderNodeType::TableCell(c) if c.clip => clip = [clip[0].max(b[0]), clip[1].max(b[1]), clip[2].min(b[2]), clip[3].min(b[3])],
        RenderNodeType::TextRun(r) => {
            if let (Some(c), Some(s), Some(at)) = (&r.cell_context, r.section_index, r.char_start) {
                if c.path.len() > 1 && !r.text.trim().is_empty() {
                    let mid = (b[1] + b[3]) / 2.0;
                    out.push(Run { key: (s, c.parent_para_index, c.path.iter().enumerate().map(|(i, e)| (e.control_index, e.cell_index, e.cell_para_index + if shift.len() == c.path.len() { shift[i] } else { 0 })).collect()), at, text: r.text.clone(), page, b, seen: mid >= clip[1] - 0.5 && mid <= clip[3] + 0.5 });
                }
            }
        }
        _ => {}
    }
    for n in &node.children { runs(n, page, clip, shift, out); }
}
fn all_runs(d: &HwpDocument) -> Vec<Run> {
    let mut v = vec![];
    for p in 0..d.page_count() {
        let t = d.build_page_render_tree(p).unwrap();
        // 종이 밖으로 나간 글자도 보이지 않는 글자다.
        let q = &t.root.bbox;
        runs(&t.root, p + 1, [q.x, q.y, q.x + q.width, q.y + q.height], &[], &mut v);
    }
    v
}
/// 쪽 수, 안 그린 글자, 두 번 그린 글자, 잘린 글자, 겹친 런 쌍, 자리 해시, 첫 문제.
fn judge(d: &HwpDocument) -> String {
    let (m, _) = texts(d);
    let v = all_runs(d);
    let mut cover: BTreeMap<&Key, Vec<(u32, u32)>> = m.iter().map(|(k, t)| (k, vec![(0, 0); t.chars().count()])).collect();
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for r in &v {
        (r.page, (r.b[0] * 2.0).round() as i64, (r.b[1] * 2.0).round() as i64, &r.key, r.at).hash(&mut h);
        if let Some(c) = cover.get_mut(&r.key) {
            for (i, _) in r.text.chars().enumerate() {
                if let Some(x) = c.get_mut(r.at + i) { x.0 += 1; x.1 += r.seen as u32; }
            }
        }
    }
    let (mut miss, mut dup, mut hid, mut why) = (0, 0, 0, String::new());
    for (k, c) in &cover {
        let (mut a, mut b, mut e) = (0, 0, 0);
        for (ch, x) in m[*k].chars().zip(c) {
            if ch.is_whitespace() || ch.is_control() || ch == '\u{fffc}' { continue; }
            if x.0 == 0 { a += 1 } else if x.1 == 0 { e += 1 }
            if x.0 > 1 { b += 1 }
        }
        if a + b + e > 0 && why.len() < 160 { why += &format!("{:?}:{a}/{b}/{e} ", k.2); }
        miss += a; dup += b; hid += e;
    }
    let mut over = 0;
    for (i, a) in v.iter().enumerate() {
        for b in v[i + 1..].iter().take_while(|b| b.page == a.page) {
            if a.key == b.key || !a.seen || !b.seen { continue; }
            let w = a.b[2].min(b.b[2]) - a.b[0].max(b.b[0]);
            let t = a.b[3].min(b.b[3]) - a.b[1].max(b.b[1]);
            if w > 2.0 && t > 0.3 * (a.b[3] - a.b[1]).min(b.b[3] - b.b[1]) { over += 1; }
        }
    }
    format!("{}\t{miss}\t{dup}\t{hid}\t{over}\t{:x}\t{why}", d.page_count(), h.finish())
}
fn sweep(f: &str) {
    let guard = |g: &dyn Fn() -> String| std::panic::catch_unwind(std::panic::AssertUnwindSafe(g)).unwrap_or("panic".into());
    let bytes = std::fs::read(f).unwrap();
    let Ok(d) = HwpDocument::new(&bytes) else { return };
    let (_, mut n) = texts(&d);
    let pages = d.page_count();
    if n.is_empty() || pages > 400 { return; }
    let put = |what: &str, d: &HwpDocument, states: &[&str]| {
        for s in states {
            let r = guard(&|| match *s {
                "live" => judge(d),
                "hwp" => judge(&HwpDocument::new(&d.export_hwp_native().unwrap()).unwrap()),
                _ => judge(&HwpDocument::new(&d.export_hwpx_native().unwrap()).unwrap()),
            });
            println!("@S\t{f}\t{what}\t{s}\t{r}");
        }
    };
    put("-", &d, &["live", "hwp", "hwpx"]);
    if pages > 60 { return; }
    // 여러 쪽에 걸친 표, 병합 칸이 많은 표부터 셋.
    let v = all_runs(&d);
    let spread = |t: &Nest| {
        let mut p: Vec<u32> = v.iter().filter(|r| r.key.0 == t.sec && r.key.1 == t.para && r.key.2.len() > t.path.len() && r.key.2[..t.path.len()] == t.path[..] && r.key.2[t.path.len()].0 == t.ctrl).map(|r| r.page).collect();
        p.dedup();
        p.len()
    };
    n.sort_by_key(|t| std::cmp::Reverse((spread(t), t.cells.iter().filter(|x| **x).count(), t.cells.len())));
    for t in n.iter().take(3) {
        let c = t.cells.len();
        if c == 0 { continue; }
        let mut at = vec![0, c / 3, c / 2, 2 * c / 3, c - 1];
        if let Some(x) = t.cells.iter().position(|x| *x) { at.extend([x, x + 1]); }
        if let Some(x) = t.cells.iter().rposition(|x| *x) { at.push(x); }
        at.sort(); at.dedup();
        for cell in at.into_iter().filter(|x| *x < c) {
            for rep in [2, 9] {
                let Ok(mut d) = HwpDocument::new(&bytes) else { continue };
                let mut p = t.path.clone();
                p.push((t.ctrl, cell, 0));
                let ok = guard(&|| String::new()).is_empty() && std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| d.insert_text_in_cell_by_path(t.sec, t.para, &p, 0, &S.repeat(rep)).is_ok())).unwrap_or(false);
                if ok { put(&format!("{}/{:?}/{} 칸{cell} x{rep}", t.para, t.path, t.ctrl), &d, &["live", "hwp", "hwpx"]); }
            }
        }
        for row in [0, t.rows / 2, t.rows - 1] {
            let Ok(mut d) = HwpDocument::new(&bytes) else { continue };
            let mut p = t.path.clone();
            p.push((t.ctrl, 0, 0));
            let ok = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| d.insert_table_row_by_path_native(t.sec, t.para, &p, row as u16, true).is_ok())).unwrap_or(false);
            if ok { put(&format!("{}/{:?}/{} 행{row}", t.para, t.path, t.ctrl), &d, &["live", "hwp", "hwpx"]); }
        }
    }
}
fn boxes(node: &RenderNode, page: u32, depth: usize) {
    let b = &node.bbox;
    match &node.node_type {
        RenderNodeType::Body { .. } => println!("쪽{page} 본문 {:.1}..{:.1}", b.y, b.y + b.height),
        RenderNodeType::Table(_) => println!("쪽{page} {}표 {:.1}..{:.1}", " ".repeat(depth), b.y, b.y + b.height),
        RenderNodeType::TableCell(c) => println!("쪽{page} {}칸{:?} r{} c{} s{} {:.1}..{:.1}", " ".repeat(depth), c.model_cell_index, c.row, c.col, c.row_span, b.y, b.y + b.height),
        RenderNodeType::TextRun(r) if !r.text.trim().is_empty() => println!("쪽{page} {}글 {:.1} {}", " ".repeat(depth), b.y, r.text.chars().take(14).collect::<String>()),
        _ => {}
    }
    for n in &node.children { boxes(n, page, depth + 1); }
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let run = move || match a[1].as_str() {
        "dump" => {
            let d = open(&a[2]);
            for (i, p) in d.document().sections[0].paragraphs.iter().enumerate() {
                println!("본문 {i} 줄{:?}", p.line_segs.iter().map(|s| (s.vertical_pos, s.line_height, s.line_spacing)).collect::<Vec<_>>());
                for x in &p.controls { if let Control::Table(t) = x { dump_table(t, 1); } }
            }
        }
        "diag" => {
            let d = state(typed(&a[2], a[3].parse().unwrap(), 0, a[4].parse().unwrap()), &a[5]);
            eprintln!("@@@ {} {} {} {} 쪽{}", a[2], a[3], a[4], a[5], d.page_count());
            for t in ["A0", "A1", "B0", "B1"] { eprintln!("@@ {t} {:?}", drawing(&d, t)); }
        }
        "boxes" => {
            let d = state(typed(&a[2], a[3].parse().unwrap(), 0, a[4].parse().unwrap()), &a[5]);
            for p in 0..d.page_count() { boxes(&d.build_page_render_tree(p).unwrap().root, p + 1, 0); }
        }
        // one <파일> <구역> <문단> <경로 a.b.c/...> <개체> <칸> <반복> <상태> <첫 쪽> <끝 쪽>
        "one" => {
            let u = |i: usize| a[i].parse::<usize>().unwrap();
            let mut d = open(&a[2]);
            let mut p: Path = a[5].split('/').filter(|x| !x.is_empty()).map(|x| { let v: Vec<usize> = x.split('.').map(|y| y.parse().unwrap()).collect(); (v[0], v[1], v[2]) }).collect();
            p.push((u(6), u(7), 0));
            if u(8) > 0 { d.insert_text_in_cell_by_path(u(3), u(4), &p, 0, &S.repeat(u(8))).expect("입력"); }
            let d = state(d, &a[9]);
            println!("판정 {}", judge(&d));
            for r in all_runs(&d).iter().filter(|r| !r.seen) { println!("안보임 쪽{} {:?} {:.1}..{:.1} {}", r.page, r.key.2, r.b[1], r.b[3], r.text); }
            for q in u(10)..=u(11).min(d.page_count() as usize) { boxes(&d.build_page_render_tree(q as u32 - 1).unwrap().root, q as u32, 0); }
        }
        "sweep" => sweep(&a[2]),
        "matrix" => {
            for f in &a[2..] {
                let mut cases = vec![(40usize, 0usize, 0usize)];
                for c in 36..52 { for r in [1, 2, 4, 12] { cases.push((c, 0, r)); } }
                for r in [1, 3, 12] { cases.push((39, 3, r)); cases.push((39, 2, r)); }
                for (c, p, r) in cases {
                    let mut line = format!("{} 칸{c} 문단{p} x{r}", f.rsplit('/').next().unwrap());
                    let made = std::panic::catch_unwind(|| ["live", "hwp", "hwpx"].map(|h| {
                        let d = state(typed(f, c, p, r), h);
                        let w: Vec<String> = ["A0", "A1", "B0", "B1"].iter().map(|t| drawing(&d, t).iter().map(|x| format!("{}:{}", x.0, x.1)).collect::<Vec<_>>().join("+")).collect();
                        format!("{}쪽 {}", d.page_count(), w.join(" "))
                    }));
                    for x in made.into_iter().flatten() { line += &format!(" | {x}"); }
                    println!("{line}");
                }
            }
        }
        _ => {}
    };
    std::thread::Builder::new().stack_size(256 << 20).spawn(run).unwrap().join().unwrap();
}
