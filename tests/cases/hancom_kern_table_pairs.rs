//! 한컴 12.30 Mac처럼 글꼴의 옛 `kern` 표 쌍으로만 커닝한다.
//!
//! 문서는 한컴에서 만든 26pt `To AV To AV Wa Ye P. To AV` 줄을 글꼴마다 커닝 끔(`-`)과
//! 켬(`K`)으로 둔 것이다. 기대값은 같은 문서를 한컴 12.30 Mac에서 PDF로 저장해 읽은
//! 낱말 시작 x(pt, 줄 시작 기준)다. 테스트 환경에는 Arial·Times New Roman·맑은 고딕·
//! 함초롬 글꼴 파일이 없으므로 내장 쌍 표가 한컴과 같은 자리를 만들어야 한다.

#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;

const FIXTURE: &[u8] = include_bytes!("../fixtures/hancom_kern_pairs.hwp");
/// 한컴 PDF 좌표는 1/600인치(0.12pt) 격자에 놓인다. 그 반올림과 글자 폭 표 차이를 둔다.
const TOLERANCE_PT: f64 = 0.2;

struct Line {
    font: String,
    text: String,
    /// 두 글자 낱말(`To`, `AV`, `P.` …)과 끝 글자의 시작 x(pt), 줄 시작 기준.
    word_starts: Vec<f64>,
    xs: Vec<f64>,
}

fn svg_attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let start = tag.find(&format!(" {name}=\""))? + name.len() + 3;
    let end = start + tag[start..].find('"')?;
    Some(&tag[start..end])
}

fn lines(core: &DocumentCore) -> Vec<Line> {
    let svg = core.render_page_svg_native(0).expect("SVG");
    let mut glyphs: Vec<(f64, f64, char, String)> = Vec::new();
    for chunk in svg.split("<text ").skip(1) {
        let Some(tag_end) = chunk.find('>') else {
            continue;
        };
        let tag = format!(" {}", &chunk[..tag_end]);
        let Some(content_end) = chunk[tag_end + 1..].find("</text>") else {
            continue;
        };
        let mut chars = chunk[tag_end + 1..tag_end + 1 + content_end].chars();
        let (Some(ch), None) = (chars.next(), chars.next()) else {
            continue;
        };
        let (Some(x), Some(y)) = (svg_attr(&tag, "x"), svg_attr(&tag, "y")) else {
            continue;
        };
        let font = svg_attr(&tag, "font-family")
            .unwrap_or_default()
            .split(',')
            .next()
            .unwrap_or_default()
            .replace("&apos;", "")
            .replace('\'', "");
        glyphs.push((y.parse().unwrap(), x.parse().unwrap(), ch, font));
    }
    let mut lines: Vec<Vec<(f64, f64, char, String)>> = Vec::new();
    for glyph in glyphs {
        match lines
            .iter_mut()
            .find(|line| (line[0].0 - glyph.0).abs() < 1e-6)
        {
            Some(line) => line.push(glyph),
            None => lines.push(vec![glyph]),
        }
    }
    lines.sort_by(|a, b| a[0].0.total_cmp(&b[0].0));
    lines
        .into_iter()
        .map(|mut line| {
            line.sort_by(|a, b| a.1.total_cmp(&b.1));
            let origin = line[0].1;
            let xs: Vec<f64> = line.iter().map(|g| (g.1 - origin) * 0.75).collect();
            Line {
                font: line[0].3.clone(),
                text: line.iter().map(|g| g.2).collect(),
                word_starts: xs.iter().copied().step_by(2).collect(),
                xs,
            }
        })
        .collect()
}

fn find<'a>(lines: &'a [Line], font: &str, end: char) -> &'a Line {
    lines
        .iter()
        .find(|line| line.font == font && line.text.ends_with(end))
        .unwrap_or_else(|| panic!("{font} {end} 줄이 없다"))
}

fn assert_hancom(line: &Line, hancom_pdf_x: &[f64]) {
    let expected: Vec<f64> = hancom_pdf_x.iter().map(|x| x - hancom_pdf_x[0]).collect();
    assert_eq!(
        line.word_starts.len(),
        expected.len(),
        "{}: {}",
        line.font,
        line.text
    );
    for (index, (ours, hancom)) in line.word_starts.iter().zip(&expected).enumerate() {
        assert!(
            (ours - hancom).abs() <= TOLERANCE_PT,
            "{} {} 낱말 {index}: 우리 {ours:.2}pt, 한컴 {hancom:.2}pt\n{:?}",
            line.font,
            line.text,
            line.word_starts
        );
    }
}

#[test]
fn builtin_kern_pairs_place_words_where_hancom_pdf_does() {
    let core = DocumentCore::from_bytes(FIXTURE).expect("한컴 문서");
    let lines = lines(&core);
    let cases: [(&str, [f64; 10], [f64; 10]); 4] = [
        (
            "Arial",
            [
                85.08, 128.40, 176.16, 219.48, 267.12, 319.20, 363.96, 401.52, 444.84, 492.60,
            ],
            [
                85.08, 125.52, 171.36, 211.80, 257.52, 308.64, 351.00, 385.20, 425.64, 471.48,
            ],
        ),
        (
            // `AV` 뒤 `V ` 쌍(−37/2048em)도 당긴다. 공백 뒤 ` T`·` W`는 당기지 않는다.
            "Times New Roman",
            [
                85.08, 126.96, 177.48, 219.36, 269.88, 318.96, 362.28, 396.24, 438.12, 488.64,
            ],
            [
                85.08, 125.16, 171.84, 211.92, 258.60, 305.64, 346.32, 377.40, 417.48, 464.16,
            ],
        ),
        (
            "함초롬돋움",
            [
                85.08, 128.04, 173.52, 216.48, 261.96, 312.96, 355.80, 393.00, 435.96, 481.44,
            ],
            [
                85.08, 125.40, 169.20, 209.52, 253.32, 303.48, 344.76, 378.36, 418.68, 462.48,
            ],
        ),
        (
            "맑은 고딕",
            [
                85.08, 127.56, 174.12, 216.60, 263.16, 314.52, 356.04, 389.52, 432.00, 478.56,
            ],
            [
                85.08, 124.68, 169.68, 209.16, 254.16, 304.44, 343.56, 372.60, 412.20, 457.20,
            ],
        ),
    ];
    for (font, off, on) in cases {
        assert_hancom(find(&lines, font, '-'), &off);
        assert_hancom(find(&lines, font, 'K'), &on);
    }

    // 함초롬바탕 줄은 줄이 넘쳐 양쪽 정렬로 공백이 늘어난다. 낱말 안 `T`→`o` 거리만 본다.
    // 한컴 PDF의 `To` 폭은 끔 32.59pt, 켬 30.19pt(−90/1000em = −2.34pt)다.
    let batang: Vec<&Line> = lines
        .iter()
        .filter(|line| line.font == "함초롬바탕" && line.text.starts_with("To"))
        .collect();
    assert_eq!(batang.len(), 2, "함초롬바탕 끔·켬 줄");
    let to_gap = |line: &Line| line.xs[1] - line.xs[0];
    let pulled = to_gap(batang[0]) - to_gap(batang[1]);
    assert!(
        (pulled - 2.34).abs() <= TOLERANCE_PT,
        "함초롬바탕 `To` {pulled:.2}pt"
    );

    // 한컴 고딕처럼 `kern` 표가 없는 글꼴(여기서는 번들 Noto Sans KR)은 켜도 그대로다.
    let noto_off = find(&lines, "Noto Sans KR", '-');
    let noto_on = find(&lines, "Noto Sans KR", 'K');
    assert_eq!(noto_off.word_starts, noto_on.word_starts);
}

#[test]
fn caret_follows_builtin_kerned_origins() {
    let core = DocumentCore::from_bytes(FIXTURE).expect("한컴 문서");
    let lines = lines(&core);
    let arial_on = find(&lines, "Arial", 'K');
    // Arial 켬 문단(문단 1)의 `To AV`: T, o, 공백, A, V
    let caret_x = |offset: usize| {
        let rect: serde_json::Value =
            serde_json::from_str(&core.get_cursor_rect_native(0, 1, offset).expect("캐럿"))
                .expect("JSON");
        rect["x"].as_f64().expect("x")
    };
    let origin = caret_x(0);
    for (offset, glyph) in [(1, 1), (3, 2), (4, 3)] {
        let ours = (caret_x(offset) - origin) * 0.75;
        assert!(
            (ours - arial_on.xs[glyph]).abs() <= 0.1,
            "offset {offset}: 캐럿 {ours:.2}pt ≠ 그린 자리 {:.2}pt",
            arial_on.xs[glyph]
        );
    }
}
