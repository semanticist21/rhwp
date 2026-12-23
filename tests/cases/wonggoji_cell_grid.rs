//! 관계형 회귀: 원고지 원본 격자 간격·글리프 폭·셀 내 위치의 비율 및 포함 관계. HWPUNIT 피치를 환산한 계약은 임의 절대 좌표 핀이 아니다.
//! 주석 갱신: 2026-11-06T08:25:01+09:00 (Asia/Seoul).
//! 직전 파일 변경: 5172f2d55c73b2ed33d4d3657d81e769bc9004c2, 작성 2026-11-06T08:13:58+09:00, 커밋 2026-11-06T08:13:58+09:00.
//! 측정일: 2026-11-06 KST. 제품 source 86709ac16711820e61baa3b87e2c4ddaac23573e.
//! Print 프로필·96 DPI·PDFium·색상 경계 보정 전 2px raw. 독립 PDF와 전체 쪽수가 같다.
//! 대응 실문서·API 저장본의 전쪽 결과이며 입력 개입·합성 분기의 전수 시각 측정으로 주장하지 않는다.
//! hancom-mac-200-b5.hwp (8629-hancom-mac-200-b5-hwp-2022): 전 1쪽, Native 최저 100.0%, fresh WASM 최저 100.0%.
//! hancom-mac-200-b5.hwp (8629-hancom-mac-200-b5-hwp-2024): 전 1쪽, Native 최저 100.0%, fresh WASM 최저 100.0%.
//! 원본·PDF SHA, 명령·원본별 전쪽 TSV·정밀 raw·대표 PNG:
//! mydocs/pr/assets/semanticist21_20261105/validation-r6/README.md 및 measurements.md.
//! 원본 형식 계약:
//! 관계형·고정형(독립 Print 전체 쪽수, 줄마다 칸 소속).
//! 주석 갱신: 2026-11-05T15:04:00+09:00 (새 파일).
//! 2026-11-05 측정 raw(96dpi, pypdfium2, 2px 실루엣 threshold_boundary_color_support_v1, compat 2024):
//! hancom-mac-200-b5.hwp 1쪽 Native 100.00000% / fresh WASM 100.00000%(미대응 0픽셀), 전1쪽 최저 같음.
//! 수정 전 devel 6e1de4062: Native 77.50756% / fresh WASM 77.59633%.
//! 근거: mydocs/pr/assets/issue_8628_wonggoji/{native,wasm,base}/ 의 TSV와 review·overlay PNG.
//!
//! 원고지 정서법(HWP5 구역 flags bit 22, HWPX `wonggojiFormat`)과 줄·글자 격자가 켜진 구역은
//! 글자를 칸에 하나씩 놓는다. 입력은 rhwp로 만든 200자 원고지 서식(B5 가로, 칸 2863HU·줄 3968HU,
//! 바탕쪽 칸 표)에 한/글 12.30 Mac에서 글을 쳐 저장한 HWP이고, 기대값은 같은 문서의 한/글 Print
//! PDF에서 읽은 줄마다의 칸 소속이다(글자 왼쪽 x를 본문 왼쪽에서 칸 폭으로 나눈 칸 번호).
#![cfg(not(target_arch = "wasm32"))]
use rhwp::document_core::DocumentCore;

const FIXTURE: &str = "tests/fixtures/wonggoji/hancom-mac-200-b5.hwp";
/// HWP5 구역 정의 flags의 원고지 정서법 비트.
const WONGGOJI_FORMAT: u32 = 1 << 22;
/// 한/글 Print PDF(hancom-mac-200-b5.pdf)의 줄마다 칸 소속. `|`가 칸 경계, 빈 칸은 공백·들여쓰기다.
/// 소문자·숫자는 두 자가 한 칸이고, 넷째 줄은 끝 칸 뒤로 `E`를 매달고 `FG`를 넘긴다.
const HANCOM_CELLS: [&str; 6] = [
    "|우|리||집||강|아|지|는||20|24|년||봄|에||태|어",
    "났|다|.||이|름|은||H|ap|py|이|고|,||아|주||귀|엽",
    "다|!||하|루|에||산|책|을||세||번||한|다|.",
    "|\"|안|녕|?|\"||하|고||인|사|했|다|.||A|B|C|D|E|FG",
    "12|34|56|78|90||끝|,||그|리|고||마|지|막||줄|입|니",
    "다|.",
];

fn fixture() -> DocumentCore {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(FIXTURE);
    DocumentCore::from_bytes(&std::fs::read(path).expect("원고지 fixture")).expect("열기")
}

fn attr(tag: &str, name: &str) -> Option<f64> {
    let key = format!(" {name}=\"");
    let start = tag.find(&key)? + key.len();
    tag[start..].split('"').next()?.parse().ok()
}

/// 쪽 SVG에서 한 글자씩 그린 text 요소의 (글자, x, 기준선 y, 글자 크기).
fn glyph_runs(svg: &str) -> Vec<(char, f64, f64, f64)> {
    let mut out = Vec::new();
    let mut rest = svg;
    while let Some(start) = rest.find("<text ") {
        rest = &rest[start..];
        let (Some(open), Some(close)) = (rest.find('>'), rest.find("</text>")) else {
            break;
        };
        let text = rest[open + 1..close]
            .replace("&quot;", "\"")
            .replace("&apos;", "'")
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&amp;", "&");
        let mut chars = text.chars();
        if let (Some(ch), None) = (chars.next(), chars.next()) {
            let tag = &rest[..open];
            if let (Some(x), Some(y), Some(size)) =
                (attr(tag, "x"), attr(tag, "y"), attr(tag, "font-size"))
            {
                out.push((ch, x, y, size));
            }
        }
        rest = &rest[close + 7..];
    }
    out
}

/// 쪽 SVG에서 한 글자씩 그린 text 요소의 (글자, x, 기준선 y).
fn glyphs(svg: &str) -> Vec<(char, f64, f64)> {
    glyph_runs(svg)
        .into_iter()
        .map(|(ch, x, y, _)| (ch, x, y))
        .collect()
}

/// 본문 영역(위 여백 아래)에 그린 글자. 바탕쪽 쪽 번호(No. 1)는 위 여백에 걸쳐 빠진다.
fn body_glyphs(core: &DocumentCore) -> Vec<(char, f64, f64)> {
    let top = f64::from(core.document().sections[0].section_def.page_def.margin_top) / 75.0;
    let svg = core.render_page_svg_native(0).expect("1쪽 SVG");
    glyph_runs(&svg)
        .into_iter()
        // 글자 상자 위(기준선 위 0.85em)가 본문 위 여백 안에 있는 글자만 본문이다.
        .filter(|(ch, _, y, size)| !ch.is_whitespace() && y - size * 0.85 >= top)
        .map(|(ch, x, y, _)| (ch, x, y))
        .collect()
}

/// 본문 글줄을 위에서부터 칸 소속 문자열로 바꾼다. 공백은 그리지 않으므로 빈 칸으로 남는다.
fn cell_lines(core: &DocumentCore) -> Vec<String> {
    let sd = &core.document().sections[0].section_def;
    let px = |hu: i32| f64::from(hu) / 75.0;
    let origin = px(sd.page_def.margin_left as i32 + sd.page_def.margin_gutter as i32);
    let cell = px(i32::from(sd.char_grid));
    let mut rows: Vec<(f64, Vec<String>)> = Vec::new();
    for (ch, x, y) in body_glyphs(core) {
        let k = ((x - origin) / cell + 0.02).floor();
        assert!(k >= 0.0, "본문 왼쪽 밖 글자 {ch} x={x}");
        let k = k as usize;
        let row = match rows.iter_mut().find(|(row_y, _)| (row_y - y).abs() < 0.5) {
            Some(row) => row,
            None => {
                rows.push((y, Vec::new()));
                rows.last_mut().unwrap()
            }
        };
        if row.1.len() <= k {
            row.1.resize(k + 1, String::new());
        }
        row.1[k].push(ch);
    }
    rows.sort_by(|a, b| a.0.total_cmp(&b.0));
    rows.into_iter().map(|(_, cells)| cells.join("|")).collect()
}

/// 글줄 기준선 사이가 모두 줄 격자 한 칸이다.
fn assert_line_pitch(core: &DocumentCore) {
    let sd = &core.document().sections[0].section_def;
    let pitch = f64::from(sd.line_grid) / 75.0;
    let mut ys: Vec<f64> = body_glyphs(core).into_iter().map(|(_, _, y)| y).collect();
    ys.sort_by(f64::total_cmp);
    ys.dedup_by(|a, b| (*a - *b).abs() < 0.5);
    assert_eq!(ys.len(), HANCOM_CELLS.len(), "글줄 수");
    for pair in ys.windows(2) {
        assert!(
            (pair[1] - pair[0] - pitch).abs() < 0.05,
            "줄 간격 {} ≠ 줄 격자 {pitch}",
            pair[1] - pair[0]
        );
    }
}

#[test]
fn hancom_manuscript_lays_glyphs_on_cells_like_hancom_print() {
    let core = fixture();
    let sd = &core.document().sections[0].section_def;
    assert_ne!(
        sd.flags & WONGGOJI_FORMAT,
        0,
        "한/글 저장본의 원고지 정서법"
    );
    assert_eq!((sd.line_grid, sd.char_grid), (3968, 2863));
    assert_eq!(core.page_count(), 1, "독립 Print 전체 쪽수");
    assert_eq!(cell_lines(&core), HANCOM_CELLS);
    assert_line_pitch(&core);
}

/// 원고지 서식처럼 저장 줄(linesegarray) 없이 연 HWPX도 한/글이 저장한 줄과 같은 칸 수로 나눈다.
#[test]
fn unlined_manuscript_paragraphs_break_like_hancom_stored_lines() {
    let mut core = fixture();
    let starts = |core: &DocumentCore| -> Vec<Vec<u32>> {
        core.document().sections[0]
            .paragraphs
            .iter()
            .map(|para| para.line_segs.iter().map(|line| line.text_start).collect())
            .collect()
    };
    let hancom = starts(&core);
    for para in core.document_mut().sections[0].paragraphs.iter_mut() {
        para.line_segs.clear();
    }
    let reopened = DocumentCore::from_bytes(&core.export_hwpx_native().expect("HWPX")).unwrap();
    assert_eq!(starts(&reopened), hancom, "한/글 저장 줄의 시작");
    assert_eq!(cell_lines(&reopened), HANCOM_CELLS);
    assert_line_pitch(&reopened);
}

/// 원고지 정서법은 HWPX에 `wonggojiFormat`으로 오가고 구역 정의 API에 격자 키로 나온다.
#[test]
fn wonggoji_format_survives_hwpx_and_section_def_api() {
    let core = fixture();
    let reopened = DocumentCore::from_bytes(&core.export_hwpx_native().expect("HWPX")).unwrap();
    let sd = &reopened.document().sections[0].section_def;
    assert_ne!(sd.flags & WONGGOJI_FORMAT, 0, "HWPX 왕복 뒤 원고지 정서법");
    let json = reopened.get_section_def_native(0).unwrap();
    for key in [
        "\"lineGrid\":3968",
        "\"charGrid\":2863",
        "\"wonggojiFormat\":true",
    ] {
        assert!(json.contains(key), "{key}: {json}");
    }
}

fn manuscript_blank() -> DocumentCore {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core.set_section_def_native(
        0,
        r#"{"lineGrid":3968,"charGrid":2863,"wonggojiFormat":true}"#,
    )
    .unwrap();
    core
}

/// 한 글자씩 친 글은 칸 수로 줄이 나뉘고, 글자는 칸 폭·줄 격자 간격으로 그려지며,
/// HWP·HWPX 저장 뒤에도 정서법·격자와 줄이 남는다. A4 본문 42520HU는 14칸이다.
#[test]
fn typed_text_breaks_by_cells_and_survives_both_formats() {
    let mut core = manuscript_blank();
    let text: Vec<char> = "가나다라마바사아자차카타파하거너더러머버서어저처커"
        .chars()
        .collect();
    // 쪽 안 빠른 입력 경로도 원고지 구역에서는 쪽 나눔을 미루지 않아야 칸에 그린다.
    for (offset, ch) in text.iter().enumerate() {
        let result = core
            .replace_body_text_local_native(0, 0, offset, 0, &ch.to_string())
            .unwrap();
        assert!(
            result.contains("\"documentPaginationPending\":false"),
            "{result}"
        );
    }
    let lines = &core.document().sections[0].paragraphs[0].line_segs;
    assert_eq!(lines.len(), 2, "25자 = 14 + 11칸");
    assert_eq!(lines[1].vertical_pos - lines[0].vertical_pos, 3968);

    core.replace_body_text_local_native(0, 0, text.len(), 0, "2024")
        .unwrap();
    let svg = core.render_page_svg_native(0).unwrap();
    // 칸으로 나눈 런이라 글리프 폭 맞춤이 칸 사이만큼 글리프를 늘이지 않는다.
    for fit in svg.split("textLength=\"").skip(1) {
        let width: f64 = fit.split('"').next().unwrap().parse().unwrap();
        assert!(width < 2863.0 / 75.0, "글리프 폭 {width}");
    }
    let at = |ch: char| {
        glyphs(&svg)
            .into_iter()
            .find(|g| g.0 == ch)
            .map(|g| (g.1, g.2))
            .unwrap()
    };
    let (ga, na, geo) = (at('가'), at('나'), at('거'));
    assert!(
        (na.0 - ga.0 - 2863.0 / 75.0).abs() < 0.05,
        "칸 폭: {ga:?} {na:?}"
    );
    // 둘째 줄 첫 글자는 첫 줄 첫 글자와 같은 칸, 줄 격자 한 칸 아래
    assert!((geo.0 - ga.0).abs() < 0.05 && (geo.1 - ga.1 - 3968.0 / 75.0).abs() < 0.05);

    for bytes in [
        core.export_hwp_native().unwrap(),
        core.export_hwpx_native().unwrap(),
    ] {
        let reopened = DocumentCore::from_bytes(&bytes).unwrap();
        let sd = &reopened.document().sections[0].section_def;
        assert_ne!(sd.flags & WONGGOJI_FORMAT, 0);
        assert_eq!((sd.line_grid, sd.char_grid), (3968, 2863));
        assert_eq!(
            reopened.document().sections[0].paragraphs[0]
                .line_segs
                .len(),
            2
        );
    }
}

/// 나눠 만든 문단과 저장 줄 없이 연 문단(HWPX)도 칸 수로 나눈 줄 그대로 그린다.
/// 글자 본래 폭의 프레임에서 다시 짜면 한 줄로 합쳐져 칸 밖으로 넘친다.
#[test]
fn split_and_unlined_paragraphs_draw_their_cell_lines() {
    let mut blank = manuscript_blank();
    blank.document_mut().sections[0].paragraphs[0]
        .line_segs
        .clear();
    let mut core = DocumentCore::from_bytes(&blank.export_hwpx_native().unwrap()).unwrap();
    // 14칸 줄: 한글 10자, 공백, Tauri 세 칸, 매단 공백 뒤 2026은 둘째 줄이다.
    core.insert_text_native(0, 0, 0, "가").unwrap();
    core.split_paragraph_native(0, 0, 1, None).unwrap();
    core.insert_text_native(0, 1, 0, "나다라마바사아자차카 Tauri 2026 ok.")
        .unwrap();
    let pitch = 3968.0 / 75.0;
    let check = |core: &DocumentCore| {
        let svg = core.render_page_svg_native(0).unwrap();
        let at = |ch: char| {
            glyphs(&svg)
                .into_iter()
                .find(|g| g.0 == ch)
                .map(|g| (g.1, g.2))
                .unwrap()
        };
        let (ga, na, two) = (at('가'), at('나'), at('2'));
        assert!(
            (na.1 - ga.1 - pitch).abs() < 0.05,
            "둘째 문단: {ga:?} {na:?}"
        );
        assert!(
            (two.1 - na.1 - pitch).abs() < 0.05 && (two.0 - na.0).abs() < 2863.0 / 75.0,
            "둘째 문단 둘째 줄: {na:?} {two:?}"
        );
    };
    check(&core);
    check(&DocumentCore::from_bytes(&core.export_hwp_native().unwrap()).unwrap());
    check(&DocumentCore::from_bytes(&core.export_hwpx_native().unwrap()).unwrap());
}

/// 글을 쓴 뒤 격자를 켜도, 서식을 바꾸거나 머리말을 넣어도 문단이 칸 수로 나뉘고 세로 위치가
/// 겹치지 않는다.
#[test]
fn turning_the_grid_on_formatting_and_header_keep_cell_lines() {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    let line = "가나다라마바사아자차카타파하거너더러머버서어저처커";
    core.insert_text_native(0, 0, 0, line).unwrap();
    core.split_paragraph_native(0, 0, 25, None).unwrap();
    core.insert_text_native(0, 1, 0, line).unwrap();
    core.split_paragraph_native(0, 1, 25, None).unwrap();
    core.insert_text_native(0, 2, 0, line).unwrap();
    core.set_section_def_native(
        0,
        r#"{"lineGrid":3968,"charGrid":2863,"wonggojiFormat":true}"#,
    )
    .unwrap();
    let check = |core: &DocumentCore, what: &str| {
        let paragraphs = &core.document().sections[0].paragraphs;
        let mut end = paragraphs[0].line_segs[0].vertical_pos;
        for (index, para) in paragraphs.iter().enumerate() {
            assert_eq!(para.line_segs.len(), 2, "{what}: 문단 {index} 줄 수");
            assert_eq!(
                para.line_segs[0].vertical_pos, end,
                "{what}: 문단 {index} 시작"
            );
            assert_eq!(
                para.line_segs[1].text_start, para.char_offsets[14],
                "{what}"
            );
            end = para.line_segs[1].vertical_pos + 3968;
        }
    };
    check(&core, "격자 켜기");
    core.apply_char_format_native(0, 1, 0, 5, r#"{"bold":true}"#)
        .unwrap();
    check(&core, "진하게");
    core.create_header_footer_native(0, true, 0).unwrap();
    check(&core, "머리말");
}

/// 쪽마다 본문 줄의 (격자 줄 번호, 칸 소속 문자열).
fn page_rows(core: &DocumentCore, page: u32) -> Vec<(i64, String)> {
    let sd = &core.document().sections[0].section_def;
    let px = |hu: i32| f64::from(hu) / 75.0;
    let (left, top) = (
        px(sd.page_def.margin_left as i32),
        px(sd.page_def.margin_top as i32),
    );
    let (cell, pitch) = (px(i32::from(sd.char_grid)), px(i32::from(sd.line_grid)));
    let svg = core.render_page_svg_native(page).expect("쪽 SVG");
    let mut rows = std::collections::BTreeMap::<i64, Vec<(f64, char)>>::new();
    for (ch, x, y, size) in glyph_runs(&svg) {
        if !ch.is_whitespace() && y - size * 0.85 >= top {
            let row = ((y - top) / pitch).floor() as i64;
            rows.entry(row).or_default().push((x, ch));
        }
    }
    rows.into_iter()
        .map(|(row, mut glyphs)| {
            glyphs.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut cells = Vec::<String>::new();
            for (x, ch) in glyphs {
                let k = ((x - left) / cell + 0.02).floor() as usize;
                cells.resize(cells.len().max(k + 1), String::new());
                cells[k].push(ch);
            }
            (row, cells.join("|"))
        })
        .collect()
}

/// 그림·도형이 있는 원고지의 줄은 막힌 칸을 비우고 격자 줄에 남는다. 쪽보다 긴 문단도 같다.
/// 기대값은 한/글 12.30이 같은 문서를 인쇄한 PDF에서 읽은 `쪽 줄 칸 소속`이다.
///
/// `line-ends-*`는 줄 끝에 걸린 라틴 낱말이다(200자는 칸 폭 2863, 400자는 2466HWPUNIT). 칸이 찬 자리에서
/// 끊고, 남는 꼬리가 세 글자 이하면 줄 끝 너머에 매달며, 넘친 글자는 다음 칸 왼쪽부터 본래 폭으로 잇는다.
/// 이 둘의 기대값은 우리 결과를 한/글 12.30 인쇄 PDF(2026-12-23)와 줄마다 글과 낱말 왼쪽 자리(1.5px 안)로
/// 맞춰 본 뒤 적었다.
#[test]
fn manuscript_rows_beside_objects_use_the_cells_hancom_uses() {
    let mut failures = Vec::new();
    for (name, hancom) in [
        (
            "beside-shapes",
            include_str!("../fixtures/wonggoji/beside-shapes.txt"),
        ),
        (
            "beside-pictures",
            include_str!("../fixtures/wonggoji/beside-pictures.txt"),
        ),
        (
            "beside-breaks",
            include_str!("../fixtures/wonggoji/beside-breaks.txt"),
        ),
        (
            "line-ends-200",
            include_str!("../fixtures/wonggoji/line-ends-200.txt"),
        ),
        (
            "line-ends-400",
            include_str!("../fixtures/wonggoji/line-ends-400.txt"),
        ),
    ] {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("tests/fixtures/wonggoji/{name}.hwpx"));
        let core = DocumentCore::from_bytes(&std::fs::read(path).expect(name)).expect("열기");
        let got: Vec<String> = (0..core.page_count())
            .flat_map(|page| {
                page_rows(&core, page)
                    .into_iter()
                    .map(move |(row, cells)| format!("{} {row} {cells}", page + 1))
            })
            .collect();
        let want: Vec<&str> = hancom.lines().collect();
        if got != want {
            let first = got.iter().zip(&want).position(|(a, b)| a != b);
            let at = first.unwrap_or(got.len().min(want.len()));
            failures.push(format!(
                "{name} {at}줄째\n  한컴 {:?}\n  결과 {:?}",
                want.get(at),
                got.get(at)
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// 칸 폭이 홀수 HWPUNIT(200자 2863)이면 반각 짝 바로 뒤의 낱자는 칸을 다 쓴 뒤에도 한 칸을 받아 가운데에 서고,
/// 짝수(400자 2466)면 그 칸 왼쪽에서 본래 폭으로 잇는다. 한/글 12.30 인쇄(2026-12-23)에서 `…ab|cd|e`의 e는
/// 200자에서 칸 왼쪽 +12px, 400자에서 +0px에 있다(칸 폭만 2466·2551·2700·2800으로 바꾼 문서도 홀짝대로다).
#[test]
fn letter_after_a_pair_takes_a_cell_only_on_odd_cell_widths() {
    for (name, takes_cell) in [("line-ends-200", true), ("line-ends-400", false)] {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("tests/fixtures/wonggoji/{name}.hwpx"));
        let core = DocumentCore::from_bytes(&std::fs::read(path).expect(name)).expect("열기");
        let sd = &core.document().sections[0].section_def;
        let left = f64::from(sd.page_def.margin_left) / 75.0;
        let cell = f64::from(sd.char_grid) / 75.0;
        let svg = core.render_page_svg_native(0).expect("1쪽 SVG");
        // 1쪽의 소문자 e는 한 칸 들인 줄 `…ab|cd|e`의 것 하나다(스물둘째 칸).
        let (_, x, _, _) = glyph_runs(&svg)
            .into_iter()
            .find(|glyph| glyph.0 == 'e')
            .expect("e");
        let offset = (x - left) / cell - 21.0;
        assert!((-0.01..0.5).contains(&offset), "{name}: {offset}");
        assert_eq!(offset > 0.2, takes_cell, "{name}: {offset}");
    }
}

/// 각주·미주 번호는 본문에서도 주석 글 앞에서도 칸 왼쪽에 붙는다. 한/글 12.30 인쇄(2026-12-23)에서 본문의
/// `1)`은 칸 왼쪽 +0px(전에는 칸 가운데로 +8px), 각주 글 앞의 `10)`과 미주 글 앞의 `1)`도 첫 칸 왼쪽이다.
#[test]
fn note_numbers_sit_at_the_left_of_their_cell() {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/wonggoji/notes.hwpx");
    let core = DocumentCore::from_bytes(&std::fs::read(path).expect("notes")).expect("열기");
    let sd = &core.document().sections[0].section_def;
    let left = f64::from(sd.page_def.margin_left) / 75.0;
    let cell = f64::from(sd.char_grid) / 75.0;
    let mut numbers = 0;
    for page in 0..core.page_count() {
        let svg = core.render_page_svg_native(page).expect("쪽 SVG");
        let mut rows = std::collections::BTreeMap::<i64, Vec<(f64, char)>>::new();
        for (ch, x, y, _) in glyph_runs(&svg) {
            rows.entry(y.round() as i64).or_default().push((x, ch));
        }
        for glyphs in rows.values_mut() {
            glyphs.sort_by(|a, b| a.0.total_cmp(&b.0));
            // 번호는 `)`로 끝나는 숫자 묶음이다. 그 첫 숫자가 칸 왼쪽에 있다.
            for close in (0..glyphs.len()).filter(|&i| glyphs[i].1 == ')') {
                let first = (0..close)
                    .rev()
                    .take_while(|&i| glyphs[i].1.is_ascii_digit())
                    .last()
                    .expect("번호 숫자");
                let cells = (glyphs[first].0 - left) / cell;
                assert!(
                    (cells - cells.round()).abs() < 0.02,
                    "{}쪽 번호 자리 {cells}",
                    page + 1
                );
                numbers += 1;
            }
        }
    }
    // 본문 번호 12개(각주 11, 미주 1)와 주석 글 앞 번호 12개
    assert_eq!(numbers, 24);
}

/// 저장본의 원고지 줄은 한/글이 적는 대로 줄 간격이 0이다. 한/글 12.30은 줄 높이+줄 간격을 줄 격자 한 칸의
/// 가운데에 놓으므로, 격자 나머지(2048HU)를 줄 간격에 적으면 글자를 칸 위로 1024HU 올려 그린다
/// (2026-12-23, 줄 간격만 다른 두 HWPX의 한/글 인쇄 PDF에서 글자 위끝 82.536pt와 72.336pt).
#[test]
fn saved_manuscript_lines_keep_hancom_line_spacing() {
    let mut core = fixture();
    let stored: Vec<i32> = core.document().sections[0]
        .paragraphs
        .iter()
        .flat_map(|para| para.line_segs.iter().map(|line| line.line_spacing))
        .collect();
    assert!(
        stored.iter().all(|spacing| *spacing == 0),
        "한/글 저장 줄 간격 {stored:?}"
    );
    // 한 문단을 고치면 구역의 원고지 줄이 모두 격자 나머지를 줄 간격에 담는다.
    core.insert_text_native(0, 0, 0, "가").unwrap();
    let fitted = &core.document().sections[0].paragraphs[1].line_segs;
    assert!(
        fitted.iter().all(|line| line.line_spacing == 3968 - 1920),
        "고친 뒤 모델의 줄 간격"
    );
    let before = cell_lines(&core);

    let hwp = DocumentCore::from_bytes(&core.export_hwp_native().expect("HWP")).unwrap();
    for (index, para) in hwp.document().sections[0].paragraphs.iter().enumerate() {
        assert!(!para.line_segs.is_empty(), "HWP {index}문단의 저장 줄");
        for line in &para.line_segs {
            assert_eq!(
                (line.line_height, line.line_spacing),
                (1920, 0),
                "HWP {index}문단"
            );
        }
    }
    assert_eq!(cell_lines(&hwp), before, "HWP로 다시 연 칸 배치");

    // HWPX는 고치지 않은 문단의 저장 줄을 그대로 적는다(고친 문단은 줄을 적지 않는다).
    let hwpx = core.export_hwpx_native().expect("HWPX");
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(&hwpx)).expect("HWPX ZIP");
    let mut xml = String::new();
    std::io::Read::read_to_string(
        &mut archive.by_name("Contents/section0.xml").expect("구역"),
        &mut xml,
    )
    .unwrap();
    let spacings: Vec<&str> = xml
        .split("<hp:lineseg ")
        .skip(1)
        .filter(|line| line.contains("vertsize=\"1920\""))
        .filter_map(|line| line.split("spacing=\"").nth(1)?.split('"').next())
        .collect();
    assert!(!spacings.is_empty(), "HWPX 본문의 저장 줄");
    assert!(
        spacings.iter().all(|spacing| *spacing == "0"),
        "HWPX 줄 간격 {spacings:?}"
    );
    let reopened = DocumentCore::from_bytes(&hwpx).unwrap();
    assert_eq!(cell_lines(&reopened), before, "HWPX로 다시 연 칸 배치");
}

/// 쪽 SVG에서 폭이 `width`px인 가로선 가운데 가장 위 것의 (y, 왼쪽 x). 본문 표의 위 괘선을 찾는다.
fn top_rule(svg: &str, width: f64) -> (f64, f64) {
    svg.split("<line")
        .skip(1)
        .filter_map(|tag| {
            let (x1, y1) = (attr(tag, "x1")?, attr(tag, "y1")?);
            let (x2, y2) = (attr(tag, "x2")?, attr(tag, "y2")?);
            ((y1 - y2).abs() < 0.01 && ((x2 - x1).abs() - width).abs() < 0.5)
                .then_some((y1, x1.min(x2)))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .expect("표 괘선")
}

/// 원고지 본문의 표는 표와 위아래 바깥 여백의 높이를 줄 격자 줄 수로 올린 띠를 차지한다. 표만 든 문단에서
/// 글자처럼 취급한 표는 띠 가운데, 들인 칸 다음 칸 왼쪽에 놓이고, 자리 차지 표는 띠 위에 놓인 뒤 표가 걸린
/// 문단의 줄이 한 줄을 더 차지한다. 글과 한 문단에 든 자리 차지 표는 문단 위끝에 놓이고 글은 띠 다음 줄부터
/// 칸에 놓인다. 그래서 표 뒤 글도 칸 줄에 선다.
///
/// 기대값은 한/글 12.30이 같은 문서를 인쇄한 PDF(2026-12-24, 200자 B5)의 표 위 괘선 자리와 글줄의 줄 번호다.
/// `table-inline`은 석 줄 표(4줄 띠), `table-float`는 안팎 여백 없는 한 줄 표(1줄 띠와 문단 줄),
/// `table-above-text`는 첫 문단의 글 다섯 자 뒤에 걸린 한 줄 표(1줄 띠)다. `-hancom`은 한/글이 저장해 표 문단에
/// 저장 줄이 있는 문서다(한 줄 표에 바깥 여백 283HU: 2줄 띠, 석 줄 자리 차지 표: 4줄 띠, 둘째 문단 글 앞의
/// 석 줄 표: 4줄 띠).
#[test]
fn tables_take_whole_grid_rows_like_hancom() {
    let cases: [(&str, f64, f64, &[i64]); 6] = [
        ("table-inline", 175.8, 147.5, &[0, 5, 6]),
        ("table-float", 155.0, 109.4, &[0, 4, 5]),
        ("table-inline-hancom", 181.4, 147.5, &[0, 3, 4]),
        ("table-float-hancom", 158.7, 109.4, &[0, 7, 8]),
        ("table-above-text", 102.1, 109.4, &[1, 2, 3]),
        ("table-above-text-hancom", 158.7, 109.4, &[0, 5, 6, 7]),
    ];
    for (name, top, left, expected) in cases {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("tests/fixtures/wonggoji/{name}.hwpx"));
        let core = DocumentCore::from_bytes(&std::fs::read(path).expect(name)).expect("열기");
        let svg = core.render_page_svg_native(0).expect("1쪽 SVG");
        // 본문 표는 폭 12000HWPUNIT(160px)이다.
        let (y, x) = top_rule(&svg, 160.0);
        assert!(
            (y - top).abs() < 0.6 && (x - left).abs() < 0.6,
            "{name}: 표 위 괘선 ({x}, {y}), 한컴 ({left}, {top})"
        );
        let rows = page_rows(&core, 0);
        let numbers: Vec<i64> = rows.iter().map(|row| row.0).collect();
        assert!(numbers.starts_with(expected), "{name}: 글줄 {numbers:?}");
        // 표 아래 글은 들인 칸부터 한 칸에 한 자씩 놓인다.
        let below = match name {
            "table-above-text" => Some((
                0,
                "|우|리|집|강|아|지|는|봄|에|태|어|났|다|이|름|은|해|피|이",
            )),
            "table-above-text-hancom" => Some((
                1,
                "|지|는|봄|에|태|어|났|다|이|름|은|해|피|이|고|아|주|귀|엽",
            )),
            _ => None,
        };
        if let Some((line, cells)) = below {
            assert_eq!(rows[line].1, cells, "{name}");
        }
    }
}

/// 원고지에서 만든 표 뒤의 글은 편집 중에도 줄 격자 줄에 선다.
#[test]
fn text_after_a_table_made_in_a_manuscript_stays_on_grid_rows() {
    for inline in [true, false] {
        let mut core = manuscript_blank();
        core.insert_text_native(0, 0, 0, "가나다라마바사").unwrap();
        if inline {
            // 글자처럼 취급한 표는 앱처럼 글 사이에 낸 빈 문단에 넣는다.
            core.split_paragraph_native(0, 0, 3, None).unwrap();
            core.split_paragraph_native(0, 1, 0, None).unwrap();
            core.create_table_ex_native(0, 1, 0, 2, 2, true, None, None)
                .unwrap();
        } else {
            core.create_table_ex_native(0, 0, 3, 2, 2, false, None, None)
                .unwrap();
        }
        let pitch = f64::from(core.document().sections[0].section_def.line_grid) / 75.0;
        let svg = core.render_page_svg_native(0).expect("1쪽 SVG");
        let baseline = |ch: char| {
            glyph_runs(&svg)
                .into_iter()
                .find(|glyph| glyph.0 == ch)
                .map(|glyph| glyph.2)
                .unwrap_or_else(|| panic!("{ch}"))
        };
        let rows = (baseline('라') - baseline('가')) / pitch;
        assert!(
            rows > 1.5 && (rows - rows.round()).abs() < 0.02,
            "inline={inline}: 표 뒤 글이 {rows}줄 아래"
        );
    }
}
