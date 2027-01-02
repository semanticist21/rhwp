//! 관계형 회귀 — 바탕쪽 글은 한컴처럼 자리차지 표를 줄 단위로 피해 앉는다.
//! 기준: 한컴오피스 한글 12.30(Mac)이 같은 HWPX를 열어 낸 PDF의 줄 자리와 저장한 줄 좌표(2026-12-22). 기대값은
//! 바탕쪽 글 영역 위끝에서 잰 줄 위끝(HWPUNIT)이고, 캐럿 자리로 재므로 편집 화면의 캐럿도 함께 확인한다.
//! - 줄 높이가 표의 바깥 여백 상자와 겹치는 첫 줄부터 표 아래로 내려간다. 맞닿은 줄과 줄간격은 겹친 것이 아니다.
//! - 띄운 표·도형·그림만 든 문단도 제 빈 줄을 차지한다. 문단 기준 표는 그 문단의 위끝에 매달리고, 혼자면 제 빈 줄은 밀지 않는다.
//! - 문단 위 간격은 표가 민 거리에 묻힌다.
//! - 문단 기준 도형·그림은 문단 위끝에서 재고, 글 앞·글 뒤만 제 문단의 표가 민 첫 줄에서 잰다.
//!
//! 입력은 합성 바탕쪽과, 개인정보가 없는 합성 문서를 한컴이 저장한 `master_table_text_flow/`다.
#![cfg(not(target_arch = "wasm32"))]
use rhwp::document_core::{DocumentCore, MASTER_PAGE_APPLY_BASE};
use rhwp::renderer::render_tree::{RenderNode, RenderNodeType};
use rhwp::wasm_api::HwpDocument;
use std::io::{Cursor, Read, Write};

const MASTER: u8 = MASTER_PAGE_APPLY_BASE;
/// 캐럿 좌표는 0.1px(7.5HWPUNIT)로 반올림된다.
const TOLERANCE_HU: f64 = 12.0;

const COLUMNS: &str = r#"<hp:ctrl><hp:colPr id="" type="NEWSPAPER" layout="LEFT" colCount="2" sameSz="1" sameGap="2268"/></hp:ctrl>"#;

/// 검은 점 하나.
const PNG: &[u8] = b"\x89PNG\x0d\x0a\x1a\x0a\x00\x00\x00\x0dIHDR\x00\x00\x00\x01\x00\x00\x00\x01\x08\x00\x00\x00\x00:~\x9bU\x00\x00\x00\x0aIDATx\x9cc`\x00\x00\x00\x02\x00\x01H\xaf\xa4q\x00\x00\x00\x00IEND\xaeB`\x82";

fn text(count: usize) -> String {
    format!("<hp:t>{}</hp:t>", "가".repeat(count))
}

fn paragraph(content: &str) -> String {
    format!(
        r#"<hp:p id="0" paraPrIDRef="0" styleIDRef="0" pageBreak="0" columnBreak="0" merged="0"><hp:run charPrIDRef="0">{content}</hp:run></hp:p>"#
    )
}

/// 두 줄 한 칸 표. 바깥 여백은 사방 283이다.
fn table(vertical: &str, horizontal: &str, offset: i32, height: i32, width: i32) -> String {
    let offset = offset as u32;
    let row = |row: usize| {
        format!(
            r#"<hp:tr><hp:tc name="" header="0" hasMargin="0" protect="0" editable="0" dirty="0" borderFillIDRef="1"><hp:subList id="" textDirection="HORIZONTAL" lineWrap="BREAK" vertAlign="CENTER" linkListIDRef="0" linkListNextIDRef="0" textWidth="0" textHeight="0" hasTextRef="0" hasNumRef="0">{}</hp:subList><hp:cellAddr colAddr="0" rowAddr="{row}"/><hp:cellSpan colSpan="1" rowSpan="1"/><hp:cellSz width="{width}" height="{}"/><hp:cellMargin left="510" right="510" top="141" bottom="141"/></hp:tc></hp:tr>"#,
            paragraph("<hp:t></hp:t>"),
            height / 2
        )
    };
    format!(
        r#"<hp:tbl id="1" zOrder="0" numberingType="TABLE" textWrap="TOP_AND_BOTTOM" textFlow="BOTH_SIDES" lock="0" dropcapstyle="None" pageBreak="CELL" repeatHeader="1" rowCnt="2" colCnt="1" cellSpacing="0" borderFillIDRef="1" noAdjust="1"><hp:sz width="{width}" widthRelTo="ABSOLUTE" height="{height}" heightRelTo="ABSOLUTE" protect="0"/><hp:pos treatAsChar="0" affectLSpacing="0" flowWithText="1" allowOverlap="0" holdAnchorAndSO="0" vertRelTo="{vertical}" horzRelTo="{horizontal}" vertAlign="TOP" horzAlign="LEFT" vertOffset="{offset}" horzOffset="0"/><hp:outMargin left="283" right="283" top="283" bottom="283"/><hp:inMargin left="510" right="510" top="141" bottom="141"/>{}{}</hp:tbl>"#,
        row(0),
        row(1)
    )
}

/// 도형·그림이 함께 쓰는 크기 15000×2000과 문단 기준 자리.
fn object_place(offset: i32) -> String {
    format!(
        r#"<hp:sz width="15000" widthRelTo="ABSOLUTE" height="2000" heightRelTo="ABSOLUTE" protect="0"/><hp:pos treatAsChar="0" affectLSpacing="0" flowWithText="0" allowOverlap="1" holdAnchorAndSO="0" vertRelTo="PARA" horzRelTo="COLUMN" vertAlign="TOP" horzAlign="LEFT" vertOffset="{offset}" horzOffset="20000"/><hp:outMargin left="0" right="0" top="0" bottom="0"/>"#
    )
}

const OBJECT_SIZE: &str = r#"<hp:offset x="0" y="0"/><hp:orgSz width="15000" height="2000"/><hp:curSz width="15000" height="2000"/><hp:flip horizontal="0" vertical="0"/><hp:rotationInfo angle="0" centerX="7500" centerY="1000" rotateimage="0"/><hp:renderingInfo><hc:transMatrix e1="1" e2="0" e3="0" e4="0" e5="1" e6="0"/><hc:scaMatrix e1="1" e2="0" e3="0" e4="0" e5="1" e6="0"/><hc:rotMatrix e1="1" e2="0" e3="0" e4="0" e5="1" e6="0"/></hp:renderingInfo>"#;

/// 문단 기준으로 놓은 사각형.
fn rect(wrap: &str, offset: i32) -> String {
    format!(
        r##"<hp:rect id="2" zOrder="1" numberingType="PICTURE" textWrap="{wrap}" textFlow="BOTH_SIDES" lock="0" dropcapstyle="None" href="" groupLevel="0" instid="2" ratio="0">{OBJECT_SIZE}<hp:lineShape color="#000000" width="33" style="SOLID" endCap="FLAT" headStyle="NORMAL" tailStyle="NORMAL" headfill="1" tailfill="1" headSz="MEDIUM_MEDIUM" tailSz="MEDIUM_MEDIUM" outlineStyle="NORMAL" alpha="0"/><hc:pt0 x="0" y="0"/><hc:pt1 x="15000" y="0"/><hc:pt2 x="15000" y="2000"/><hc:pt3 x="0" y="2000"/>{}</hp:rect>"##,
        object_place(offset)
    )
}

/// 문단 기준으로 놓은 그림. 그림 자료는 [`master_doc`]이 넣는다.
fn picture(wrap: &str, offset: i32) -> String {
    format!(
        r#"<hp:pic id="3" zOrder="1" numberingType="PICTURE" textWrap="{wrap}" textFlow="BOTH_SIDES" lock="0" dropcapstyle="None" href="" groupLevel="0" instid="3" reverse="0">{OBJECT_SIZE}<hp:imgRect><hc:pt0 x="0" y="0"/><hc:pt1 x="15000" y="0"/><hc:pt2 x="15000" y="2000"/><hc:pt3 x="0" y="2000"/></hp:imgRect><hp:imgClip left="0" right="15000" top="0" bottom="2000"/><hp:inMargin left="0" right="0" top="0" bottom="0"/><hp:imgDim dimwidth="15000" dimheight="2000"/><hc:img binaryItemIDRef="image1" bright="0" contrast="0" effect="REAL_PIC" alpha="0"/><hp:effects/>{}</hp:pic>"#,
        object_place(offset)
    )
}

fn page_table(offset: i32, height: i32) -> String {
    table("PAGE", "PAGE", offset, height, 41954)
}

fn para_table(offset: i32, height: i32) -> String {
    table("PARA", "PAGE", offset, height, 41954)
}

/// 바탕쪽 문단을 `contents`로 채운 문서. 줄 정보는 없어 엔진이 줄을 낸다.
fn master_doc(contents: &[String]) -> HwpDocument {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    doc.create_master_page_native(0, r#"{"applyTo":0}"#)
        .unwrap();
    let mut archive = zip::ZipArchive::new(Cursor::new(doc.export_hwpx_native().unwrap())).unwrap();
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let mut replaced = false;
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).unwrap();
        let name = entry.name().unwrap().to_string();
        let mut data = Vec::new();
        entry.read_to_end(&mut data).unwrap();
        if name.starts_with("Contents/masterpage") {
            let xml = String::from_utf8(data).unwrap();
            let start = xml.find("<hp:p ").unwrap();
            let end = xml.rfind("</hp:subList>").unwrap();
            let paragraphs: String = contents.iter().map(|c| paragraph(c)).collect();
            data = format!("{}{paragraphs}{}", &xml[..start], &xml[end..]).into_bytes();
            replaced = true;
        } else if name == "Contents/content.hpf" {
            data = String::from_utf8(data)
                .unwrap()
                .replace(
                    "</opf:manifest>",
                    r#"<opf:item id="image1" href="BinData/image1.png" media-type="image/png" isEmbeded="1"/></opf:manifest>"#,
                )
                .into_bytes();
        }
        let options =
            zip::write::SimpleFileOptions::default().compression_method(entry.compression());
        out.start_file(name, options).unwrap();
        out.write_all(&data).unwrap();
    }
    assert!(replaced, "바탕쪽 파일이 있어야 한다");
    out.start_file(
        "BinData/image1.png",
        zip::write::SimpleFileOptions::default(),
    )
    .unwrap();
    out.write_all(PNG).unwrap();
    HwpDocument::from_bytes(&out.finish().unwrap().into_inner()).unwrap()
}

/// 연 그대로와, HWP·HWPX로 저장해 다시 연 문서를 차례로 본다.
fn each_form(doc: &DocumentCore, check: impl Fn(&str, &DocumentCore)) {
    check("연 문서", doc);
    let hwp = doc.export_hwp_with_adapter_snapshot().unwrap();
    check("HWP", &DocumentCore::from_bytes(&hwp).unwrap());
    let hwpx = doc.export_hwpx_native().unwrap();
    check("HWPX", &DocumentCore::from_bytes(&hwpx).unwrap());
}

fn json(text: &str) -> serde_json::Value {
    serde_json::from_str(text).unwrap()
}

fn caret(core: &DocumentCore, para: usize, offset: usize) -> (f64, f64, f64) {
    let rect = json(
        &core
            .get_cursor_rect_in_header_footer_native(0, false, MASTER, para, offset, 0)
            .unwrap(),
    );
    let read = |key: &str| rect[key].as_f64().unwrap();
    (read("x"), read("y"), read("height"))
}

/// 문단마다 줄의 (위끝 HWPUNIT, 줄 첫 글자 번호). 글 영역 맨 위 줄의 캐럿을 0으로 잰다.
fn line_starts(core: &DocumentCore) -> Vec<Vec<(f64, usize)>> {
    let page = &core.document().sections[0].section_def.page_def;
    // 10pt 글자의 캐럿은 줄 위끝(높이 1000·기준선 850)에서 850 − 800만큼 아래다.
    let top = f64::from(page.margin_top + page.margin_header) + 50.0;
    core.document().sections[0].section_def.master_pages[0]
        .paragraphs
        .iter()
        .enumerate()
        .map(|(p, para)| {
            let mut lines: Vec<(f64, usize)> = Vec::new();
            for offset in 0..para.text.chars().count().max(1) {
                let y = caret(core, p, offset).1 * 75.0 - top;
                if lines.last().is_none_or(|last| (last.0 - y).abs() > 50.0) {
                    lines.push((y, offset));
                }
            }
            lines
        })
        .collect()
}

/// 바탕쪽 글 영역 위끝에서 잰 노드 위끝(HWPUNIT). 그린 차례다.
fn node_tops(core: &DocumentCore, matches: fn(&RenderNode) -> bool) -> Vec<f64> {
    fn walk(node: &RenderNode, matches: fn(&RenderNode) -> bool, out: &mut Vec<f64>) {
        if matches(node) {
            out.push(node.bbox.y * 75.0);
        }
        node.children
            .iter()
            .for_each(|child| walk(child, matches, out));
    }
    let page = &core.document().sections[0].section_def.page_def;
    let top = f64::from(page.margin_top + page.margin_header);
    let mut found = Vec::new();
    walk(
        &core.build_page_render_tree(0).unwrap().root,
        matches,
        &mut found,
    );
    found.iter().map(|y| y - top).collect()
}

fn table_tops(core: &DocumentCore) -> Vec<f64> {
    node_tops(core, |node| {
        matches!(node.node_type, RenderNodeType::Table(_))
    })
}

/// [`rect`]와 [`picture`]의 위끝을 위에서부터 견준다.
fn assert_objects(name: &str, core: &DocumentCore, expected: &[i32]) {
    let mut tops = node_tops(core, |node| {
        matches!(
            node.node_type,
            RenderNodeType::Rectangle(_) | RenderNodeType::Image(_)
        ) && (node.bbox.height * 75.0 - 2000.0).abs() < 50.0
    });
    tops.sort_by(f64::total_cmp);
    assert!(
        tops.len() == expected.len()
            && tops
                .iter()
                .zip(expected)
                .all(|(a, b)| (a - f64::from(*b)).abs() <= TOLERANCE_HU),
        "{name} 도형\n  엔진 {tops:?}\n  한컴 {expected:?}"
    );
}

fn assert_lines(name: &str, core: &DocumentCore, expected: &[&[i32]]) {
    let lines = line_starts(core);
    let tops: Vec<Vec<i32>> = lines
        .iter()
        .map(|para| para.iter().map(|line| line.0.round() as i32).collect())
        .collect();
    let close = tops.len() == expected.len()
        && tops.iter().zip(expected).all(|(got, want)| {
            got.len() == want.len()
                && got
                    .iter()
                    .zip(*want)
                    .all(|(a, b)| f64::from(a - b).abs() <= TOLERANCE_HU)
        });
    assert!(close, "{name}\n  엔진 {tops:?}\n  한컴 {expected:?}");
}

#[test]
fn master_lines_clear_page_anchored_tables_one_line_at_a_time_like_hancom() {
    let cases: Vec<(&str, Vec<String>, Vec<&[i32]>)> = vec![
        (
            "표 앞 문단의 둘째 줄부터 겹침",
            vec![text(120), page_table(1600, 6000), text(60)],
            vec![&[0, 8166, 9766], &[11366], &[12966, 14566]],
        ),
        (
            "첫 줄과 맞닿은 표",
            vec![text(120), page_table(1000, 6000), text(60)],
            vec![&[0, 7566, 9166], &[10766], &[12366, 13966]],
        ),
        (
            "첫 줄과 1HWPUNIT 겹친 표",
            vec![text(120), page_table(999, 6000), text(60)],
            vec![&[7565, 9165, 10765], &[12365], &[13965, 15565]],
        ),
        (
            "표 문단이 먼저이고 표가 아래에 있음",
            vec![page_table(5000, 6000), text(200)],
            vec![&[0], &[1600, 3200, 11566, 13166, 14766]],
        ),
        (
            "제 글이 있는 표 문단",
            vec![
                text(120),
                format!("{}{}", page_table(5000, 6000), text(120)),
                text(60),
            ],
            vec![&[0, 1600, 3200], &[11566, 13166, 14766], &[16366, 17966]],
        ),
        (
            "한 줄이 못 들어가는 표 사이 900",
            vec![
                text(120),
                format!("{}{}", page_table(1600, 4000), page_table(7066, 4000)),
                text(60),
            ],
            vec![&[0, 11632, 13232], &[14832], &[16432, 18032]],
        ),
        (
            "한 줄이 꼭 들어가는 표 사이 1000",
            vec![
                text(120),
                format!("{}{}", page_table(1600, 4000), page_table(7166, 4000)),
                text(60),
            ],
            vec![&[0, 6166, 11732], &[13332], &[14932, 16532]],
        ),
        (
            "서로 겹친 두 표",
            vec![
                text(120),
                page_table(1600, 4000),
                page_table(3000, 4000),
                text(60),
            ],
            vec![&[0, 7566, 9166], &[10766], &[12366], &[13966, 15566]],
        ),
    ];
    for (name, contents, expected) in cases {
        each_form(&master_doc(&contents), |format, core| {
            assert_lines(&format!("{name} ({format})"), core, &expected);
        });
    }
}

#[test]
fn master_paragraph_anchored_tables_hang_from_their_paragraph_like_hancom() {
    let cases: Vec<(&str, Vec<String>, Vec<&[i32]>)> = vec![
        (
            "빈 표 문단",
            vec![text(120), para_table(0, 6000), text(60)],
            vec![&[0, 1600, 3200], &[4800], &[11366, 12966]],
        ),
        (
            "빈 표 문단, 표를 5000 내림",
            vec![text(120), para_table(5000, 4000), text(200)],
            vec![
                &[0, 1600, 3200],
                &[4800],
                &[6400, 8000, 14366, 15966, 17566],
            ],
        ),
        (
            "글이 있는 표 문단",
            vec![
                text(120),
                format!("{}{}", para_table(0, 6000), text(60)),
                text(60),
            ],
            vec![&[0, 1600, 3200], &[11366, 12966], &[14566, 16166]],
        ),
        (
            "글이 있는 표 문단, 표를 2000 내림",
            vec![
                text(120),
                format!("{}{}", para_table(2000, 6000), text(60)),
                text(60),
            ],
            vec![&[0, 1600, 3200], &[4800, 13366], &[14966, 16566]],
        ),
        (
            "뒤 문단의 쪽 기준 표에 걸린 표 문단",
            vec![
                text(20),
                para_table(0, 4000),
                page_table(1000, 4000),
                text(60),
            ],
            vec![&[0], &[5566], &[10132], &[11732, 13332]],
        ),
    ];
    for (name, contents, expected) in cases {
        each_form(&master_doc(&contents), |format, core| {
            assert_lines(&format!("{name} ({format})"), core, &expected);
        });
    }
}

/// 기대값은 한컴 12.30(Mac) PDF의 줄·괘선 자리다(2026-12-22~24).
/// - 문단 기준 표는 앞 문단의 표와 제 문단의 다른 표를 피해 내려간다. 제 문단의 쪽 기준 표는 차례와 상관없이 먼저다.
/// - 가로로 겹치지 않거나, 겹침을 허용했거나, 쪽 영역 안으로 제한하지 않은 표는 내려가지 않는다. 겹침을 허용한
///   표는 뒤 표를 밀지도 않는다.
/// - 빈 문단에 띄운 표·도형이 둘 이상이면 제 빈 줄도 표를 피한다.
#[test]
fn master_paragraph_anchored_tables_stack_below_earlier_tables_like_hancom() {
    let narrow = |offset: i32, height: i32| table("PARA", "PAGE", offset, height, 15000);
    let two = || format!("{}{}", para_table(0, 4000), para_table(0, 6000));
    let before = || text(120);
    let after = || text(60);
    let cases: Vec<(&str, Vec<String>, Vec<&[i32]>, &[i32])> = vec![
        (
            "문단 기준 둘",
            vec![before(), two(), after()],
            vec![&[0, 1600, 3200], &[15932], &[17532, 19132]],
            &[5083, 9649],
        ),
        (
            "문단 기준 둘과 글",
            vec![before(), format!("{}{}", two(), text(60)), after()],
            vec![&[0, 1600, 3200], &[15932, 17532], &[19132, 20732]],
            &[5083, 9649],
        ),
        (
            "쪽 기준과 문단 기준",
            vec![
                before(),
                format!("{}{}", page_table(9000, 4000), para_table(0, 4000)),
                after(),
            ],
            vec![&[0, 1600, 3200], &[4800], &[6400, 8000]],
            &[9283, 13849],
        ),
        (
            "쪽 기준과 문단 기준과 글",
            vec![
                before(),
                format!(
                    "{}{}{}",
                    page_table(9000, 4000),
                    para_table(0, 4000),
                    text(100)
                ),
                after(),
            ],
            vec![&[0, 1600, 3200], &[4800, 6400, 8000], &[18132, 19732]],
            &[9283, 13849],
        ),
        (
            "문단 기준 다음에 멀리 있는 쪽 기준",
            vec![
                before(),
                format!("{}{}", para_table(0, 4000), page_table(30000, 4000)),
                after(),
            ],
            vec![&[0, 1600, 3200], &[9366], &[10966, 12566]],
            &[5083, 30283],
        ),
        (
            "문단 기준 다음에 걸리는 쪽 기준",
            vec![
                before(),
                format!("{}{}", para_table(0, 4000), page_table(5000, 4000)),
                after(),
            ],
            vec![&[0, 1600, 3200], &[14132], &[15732, 17332]],
            &[5283, 9849],
        ),
        (
            "문단 기준과 글 앞 도형",
            vec![
                before(),
                format!("{}{}", para_table(0, 4000), rect("IN_FRONT_OF_TEXT", 3000)),
                after(),
            ],
            vec![&[0, 1600, 3200], &[9366], &[10966, 12566]],
            &[5083],
        ),
        (
            "걸리는 쪽 기준과 글 앞 도형",
            vec![
                before(),
                format!(
                    "{}{}",
                    page_table(5000, 4000),
                    rect("IN_FRONT_OF_TEXT", 3000)
                ),
                after(),
            ],
            vec![&[0, 1600, 3200], &[9566], &[11166, 12766]],
            &[5283],
        ),
        (
            "나란한 문단 기준 둘",
            vec![
                before(),
                format!(
                    "{}{}",
                    narrow(0, 4000),
                    narrow(0, 4000).replace(r#"horzOffset="0""#, r#"horzOffset="20000""#)
                ),
                after(),
            ],
            vec![&[0, 1600, 3200], &[9366], &[10966, 12566]],
            &[5083, 5083],
        ),
        (
            "겹침을 허용한 둘",
            vec![
                before(),
                two().replace(r#"allowOverlap="0""#, r#"allowOverlap="1""#),
                after(),
            ],
            vec![&[0, 1600, 3200], &[11366], &[12966, 14566]],
            &[5083, 5083],
        ),
        (
            "겹침을 허용한 표 다음",
            vec![
                before(),
                format!(
                    "{}{}",
                    para_table(0, 4000).replace(r#"allowOverlap="0""#, r#"allowOverlap="1""#),
                    para_table(0, 6000)
                ),
                after(),
            ],
            vec![&[0, 1600, 3200], &[11366], &[12966, 14566]],
            &[5083, 5083],
        ),
        (
            "쪽 영역 안으로 제한하지 않은 표 다음",
            vec![
                before(),
                format!(
                    "{}{}",
                    para_table(0, 4000).replace(r#"flowWithText="1""#, r#"flowWithText="0""#),
                    para_table(0, 6000)
                ),
                after(),
            ],
            vec![&[0, 1600, 3200], &[15932], &[17532, 19132]],
            &[5083, 9649],
        ),
        (
            "쪽 영역 안으로 제한하지 않은 둘",
            vec![
                before(),
                two().replace(r#"flowWithText="1""#, r#"flowWithText="0""#),
                after(),
            ],
            vec![&[0, 1600, 3200], &[11366], &[12966, 14566]],
            &[5083, 5083],
        ),
        (
            "앞 문단의 내린 문단 기준 표",
            vec![
                before(),
                para_table(3000, 4000),
                para_table(0, 4000),
                after(),
            ],
            vec![&[0, 1600, 3200], &[4800], &[6400], &[16932, 18532]],
            &[8083, 12649],
        ),
        (
            "앞 문단의 쪽 기준 표",
            vec![
                before(),
                page_table(9000, 4000),
                para_table(0, 4000),
                after(),
            ],
            vec![&[0, 1600, 3200], &[4800], &[6400], &[8000, 18132]],
            &[9283, 13849],
        ),
        (
            "뒤 문단의 쪽 기준 표는 앞 표를 밀지 않음",
            vec![
                text(20),
                para_table(0, 4000),
                page_table(3000, 6000),
                after(),
            ],
            vec![&[0], &[1600], &[9566], &[11166, 12766]],
            &[1883, 3283],
        ),
        (
            "두 단",
            vec![
                format!("{COLUMNS}{}", text(80)),
                format!("{}{}", narrow(0, 4000), narrow(0, 6000)),
                text(40),
            ],
            vec![&[0, 1600, 3200, 4800], &[17532], &[19132, 20732]],
            &[6683, 11249],
        ),
    ];
    for (name, contents, lines, tables) in cases {
        each_form(&master_doc(&contents), |format, core| {
            assert_lines(&format!("{name} ({format})"), core, &lines);
            let mut tops = table_tops(core);
            tops.sort_by(f64::total_cmp);
            assert!(
                tops.len() == tables.len()
                    && tops
                        .iter()
                        .zip(tables)
                        .all(|(a, b)| (a - f64::from(*b)).abs() <= TOLERANCE_HU),
                "{name} ({format}) 표\n  엔진 {tops:?}\n  한컴 {tables:?}"
            );
        });
    }
}

/// 문단 기준 표와 한 문단에 든 문단 기준 도형·그림. 기대값은 한컴 12.30(Mac) PDF에서 읽은 자리다(2026-12-24).
/// - 글 앞·글 뒤는 표가 민 첫 줄에서, 나머지 감싸기는 문단 위끝에서 잰다.
/// - 문단에 든 차례와 글이 있는지는 상관없다. 표는 늘 문단 위끝에 매달린다.
#[test]
fn master_shapes_beside_a_paragraph_table_hang_like_hancom() {
    let narrow = || table("PARA", "PAGE", 0, 4000, 15000);
    let front = |offset: i32| rect("IN_FRONT_OF_TEXT", offset);
    let mut cases: Vec<(String, String, Vec<&[i32]>, i32)> = vec![
        (
            "도형 먼저".into(),
            format!("{}{}", front(3000), para_table(0, 4000)),
            vec![&[9366], &[10966, 12566]],
            12376,
        ),
        (
            "표 둘".into(),
            format!(
                "{}{}{}",
                para_table(0, 4000),
                para_table(0, 6000),
                front(3000)
            ),
            vec![&[15932], &[17532, 19132]],
            18940,
        ),
        (
            "글이 있음".into(),
            format!("{}{}{}", para_table(0, 4000), front(3000), text(60)),
            vec![&[9366, 10966], &[12566, 14166]],
            12376,
        ),
        (
            "표 둘과 글".into(),
            format!(
                "{}{}{}{}",
                para_table(0, 4000),
                para_table(0, 6000),
                front(3000),
                text(60)
            ),
            vec![&[15932, 17532], &[19132, 20732]],
            18940,
        ),
        (
            "쪽 기준 표".into(),
            format!("{}{}", page_table(5000, 4000), front(3000)),
            vec![&[9566], &[11166, 12766]],
            12568,
        ),
        (
            "글만 있음".into(),
            format!("{}{}", front(3000), text(60)),
            vec![&[4800, 6400], &[8000, 9600]],
            7804,
        ),
        (
            "글 앞 그림".into(),
            format!(
                "{}{}",
                para_table(0, 4000),
                picture("IN_FRONT_OF_TEXT", 3000)
            ),
            vec![&[9366], &[10966, 12566]],
            12376,
        ),
        (
            "어울림 그림".into(),
            format!("{}{}", narrow(), picture("SQUARE", 3000)),
            vec![&[9366], &[10966, 12566]],
            7804,
        ),
    ];
    for (wrap, near, far) in [
        ("IN_FRONT_OF_TEXT", 12376, 29368),
        ("BEHIND_TEXT", 12376, 29368),
        ("SQUARE", 7804, 24808),
        ("TIGHT", 7804, 24808),
        ("THROUGH", 7804, 24808),
    ] {
        for (offset, top) in [(3000, near), (20000, far)] {
            cases.push((
                format!("{wrap} {offset}"),
                format!("{}{}", narrow(), rect(wrap, offset)),
                vec![&[9366], &[10966, 12566]],
                top,
            ));
        }
    }
    for (name, host, rest, top) in cases {
        let doc = master_doc(&[text(120), host, text(60)]);
        each_form(&doc, |format, core| {
            let name = format!("{name} ({format})");
            let mut lines: Vec<&[i32]> = vec![&[0, 1600, 3200]];
            lines.extend(&rest);
            assert_lines(&name, core, &lines);
            assert_objects(&name, core, &[top]);
            for table in table_tops(core) {
                assert!(
                    [5083.0, 9649.0, 5283.0]
                        .iter()
                        .any(|want| (table - want).abs() <= TOLERANCE_HU),
                    "{name} 표 {table}"
                );
            }
        });
    }
    // 문단 위 간격은 문단 위끝에 들지 않고, 단이 둘이면 그 단의 줄에서 잰다.
    let mut spaced = master_doc(&[
        text(120),
        format!("{}{}", para_table(0, 4000), front(3000)),
        text(60),
    ]);
    let core: &mut DocumentCore = &mut spaced;
    core.apply_para_format_in_hf_native(
        0,
        false,
        MASTER,
        1,
        r#"{"spacingBefore":1400,"spacingAfter":600}"#,
    )
    .unwrap();
    each_form(&spaced, |format, core| {
        let lines: [&[i32]; 3] = [&[0, 1600, 3200], &[9366], &[11266, 12866]];
        assert_lines(&format!("문단 간격 ({format})"), core, &lines);
        assert_objects(&format!("문단 간격 ({format})"), core, &[11668]);
    });
    let columns = master_doc(&[
        format!("{COLUMNS}{}", text(80)),
        format!("{}{}", narrow(), front(3000)),
        text(40),
    ]);
    each_form(&columns, |format, core| {
        let lines: [&[i32]; 3] = [&[0, 1600, 3200, 4800], &[10966], &[12566, 14166]];
        assert_lines(&format!("두 단 ({format})"), core, &lines);
        assert_objects(&format!("두 단 ({format})"), core, &[13972]);
    });
}

/// 띄운 도형·그림만 든 빈 문단. 기대값은 한컴 12.30(Mac) PDF에서 읽은 자리다(2026-12-24).
/// - 감싸기와 세로 기준에 상관없이 한 줄을 차지하고, 자리차지는 표처럼 줄 단위로 글을 민다.
/// - 띄운 개체가 둘 이상이면 제 빈 줄도 자리차지 개체를 피한다.
#[test]
fn an_empty_paragraph_with_only_shapes_takes_one_line_like_hancom() {
    let front = |offset: i32| rect("IN_FRONT_OF_TEXT", offset);
    let block = |offset: i32| rect("TOP_AND_BOTTOM", offset);
    let mut cases: Vec<(String, Vec<String>, Vec<&[i32]>, Vec<i32>)> = vec![
        (
            "자리차지 3000".into(),
            vec![block(3000)],
            vec![&[4800], &[6400, 9804]],
            vec![7804],
        ),
        (
            "자리차지 0".into(),
            vec![block(0)],
            vec![&[4800], &[6804, 8400]],
            vec![4804],
        ),
        (
            "자리차지 그림 0".into(),
            vec![picture("TOP_AND_BOTTOM", 0)],
            vec![&[4800], &[6804, 8400]],
            vec![4804],
        ),
        (
            "글 앞 그림".into(),
            vec![picture("IN_FRONT_OF_TEXT", 3000)],
            vec![&[4800], &[6400, 8000]],
            vec![7804],
        ),
        (
            "표와 자리차지 3000".into(),
            vec![format!(
                "{}{}",
                table("PARA", "PAGE", 0, 4000, 15000),
                block(3000)
            )],
            vec![&[9800], &[11400, 12996]],
            vec![7804],
        ),
        (
            "자리차지와 글 앞".into(),
            vec![format!("{}{}", block(0), front(3000))],
            vec![&[6800], &[8400, 9996]],
            vec![4804, 9804],
        ),
        (
            "쪽 기준 표 다음 문단".into(),
            vec![page_table(5000, 4000), front(3000)],
            vec![&[9566], &[11166], &[12768, 14364]],
            vec![14176],
        ),
        (
            "쪽 기준 표 다음 문단의 그림".into(),
            vec![page_table(5000, 4000), picture("IN_FRONT_OF_TEXT", 3000)],
            vec![&[9566], &[11166], &[12768, 14364]],
            vec![14175],
        ),
        (
            "두 문단".into(),
            vec![front(3000), front(3000)],
            vec![&[4800], &[6400], &[8004, 9600]],
            vec![7804, 9404],
        ),
        (
            "쪽 기준".into(),
            vec![front(30000).replace(r#"vertRelTo="PARA""#, r#"vertRelTo="PAGE""#)],
            vec![&[4800], &[6400, 8000]],
            vec![30004],
        ),
    ];
    for wrap in [
        "IN_FRONT_OF_TEXT",
        "BEHIND_TEXT",
        "SQUARE",
        "TIGHT",
        "THROUGH",
        "TOP_AND_BOTTOM",
    ] {
        cases.push((
            format!("{wrap} 20000"),
            vec![rect(wrap, 20000)],
            vec![&[4800], &[6400, 8000]],
            vec![24808],
        ));
    }
    for (name, hosts, rest, objects) in cases {
        let mut contents = vec![text(120)];
        contents.extend(hosts);
        contents.push(text(60));
        each_form(&master_doc(&contents), |format, core| {
            let name = format!("{name} ({format})");
            let mut lines: Vec<&[i32]> = vec![&[0, 1600, 3200]];
            lines.extend(&rest);
            assert_lines(&name, core, &lines);
            assert_objects(&name, core, &objects);
        });
    }
}

/// 문단 기준 자리차지 도형과 글이 한 문단에 들면 글은 앞 문단 아래, 도형 아래에 앉는다. 기대값은 한컴
/// 12.30(Mac) PDF에서 읽은 자리다(2026-12-24, 글 6804·8400과 뒤 문단 9996·11604).
#[test]
fn a_master_paragraph_with_a_block_shape_and_text_sits_below_both_like_hancom() {
    let host = format!("{}{}", rect("TOP_AND_BOTTOM", 0), text(60));
    each_form(&master_doc(&[text(120), host, text(60)]), |format, core| {
        let lines: [&[i32]; 3] = [&[0, 1600, 3200], &[6804, 8400], &[9996, 11604]];
        assert_lines(format, core, &lines);
        assert_objects(format, core, &[4804]);
    });
}

/// 자리차지가 아닌 띄운 표만 든 빈 문단도 제 줄 하나를 차지한다(한컴 PDF의 뒤 문단 첫 줄 6400).
/// 편집 화면에서 새로 만든 바탕쪽 문단은 글자 모양을 적지 않는다. 개체를 넣어도 빈 줄의 캐럿은 그 자리에 있다.
#[test]
fn the_caret_of_a_new_master_page_stays_when_a_shape_is_added() {
    for wrap in ["InFrontOfText", "BehindText", "Square", "TopAndBottom"] {
        let mut doc = HwpDocument::create_empty();
        doc.create_blank_document_native().unwrap();
        doc.create_master_page_native(0, r#"{"applyTo":0}"#)
            .unwrap();
        let before = caret(&doc, 0, 0);
        let shape = serde_json::json!({
            "sectionIdx": 0, "paraIdx": rhwp::document_core::MASTER_PAGE_ROOT_PARA,
            "cellPath": [{"controlIndex": 0, "cellIndex": 0, "cellParaIndex": 0}],
            "charOffset": 0, "shapeType": "rectangle", "width": 7200, "height": 3600,
            "horzOffset": 0, "vertOffset": 20000, "treatAsChar": false, "textWrap": wrap,
        });
        doc.create_shape_control(&shape.to_string()).unwrap();
        assert_eq!(caret(&doc, 0, 0), before, "{wrap}");
    }
}

#[test]
fn an_empty_paragraph_with_only_an_overlay_or_square_table_takes_one_line_like_hancom() {
    for (wrap, offset, width) in [("BEHIND_TEXT", 1600, 41954), ("SQUARE", 20000, 8000)] {
        let host = table("PAGE", "PAGE", offset, 6000, width).replace("TOP_AND_BOTTOM", wrap);
        each_form(&master_doc(&[text(120), host, text(60)]), |format, core| {
            assert_lines(
                &format!("{wrap} ({format})"),
                core,
                &[&[0, 1600, 3200], &[4800], &[6400, 8000]],
            );
        });
    }
}

#[test]
fn master_paragraph_spacing_is_absorbed_by_the_table_band_like_hancom() {
    let mut doc = master_doc(&[text(120), text(120), page_table(5000, 6000), text(60)]);
    let core: &mut DocumentCore = &mut doc;
    for para in 0..4 {
        core.apply_para_format_in_hf_native(
            0,
            false,
            MASTER,
            para,
            r#"{"spacingBefore":1400,"spacingAfter":600}"#,
        )
        .unwrap();
    }
    each_form(&doc, |format, core| {
        assert_lines(
            format,
            core,
            &[
                &[700, 2300, 3900],
                &[11566, 13166, 14766],
                &[17366],
                &[19966, 21566],
            ],
        );
    });
}

#[test]
fn master_columns_clear_a_table_in_each_column_like_hancom() {
    let doc = master_doc(&[
        format!("{COLUMNS}{}", text(900)),
        page_table(3000, 4000),
        text(120),
    ]);
    each_form(&doc, |format, core| {
        let lines = line_starts(core);
        let mut tops: Vec<i32> = lines[0].iter().map(|line| line.0.round() as i32).collect();
        let second = tops.split_off(38);
        let near = |got: &[i32], want: &[i32]| {
            got.iter()
                .zip(want)
                .all(|(a, b)| f64::from(a - b).abs() <= TOLERANCE_HU)
        };
        assert!(
            near(&tops, &[0, 1600, 7566, 9166]) && near(&tops[37..], &[63566]),
            "{format} 첫 단 {tops:?}"
        );
        assert!(
            second.len() == 7 && near(&second, &[0, 1600, 7566, 9166, 10766, 12366, 13966]),
            "{format} 둘째 단 {second:?}"
        );
        assert!(near(&[lines[2][0].0.round() as i32], &[17166]), "{format}");
    });
    // 표에 밀려 마지막 단을 넘친 글도 그 단 아래로 이어 그린다.
    let doc = master_doc(&[
        format!("{COLUMNS}{}", text(440)),
        page_table(9000, 50000),
        text(120),
    ]);
    each_form(&doc, |format, core| {
        let lines = line_starts(core);
        let overflowed: Vec<f64> = lines[0][20..].iter().map(|line| line.0).collect();
        assert!(
            overflowed.len() == 2
                && (overflowed[0] - 65966.0).abs() <= TOLERANCE_HU
                && (overflowed[1] - 67566.0).abs() <= TOLERANCE_HU,
            "{format} {overflowed:?}"
        );
        assert!(
            (lines[2][0].0 - 70766.0).abs() <= TOLERANCE_HU,
            "{format} {:?}",
            lines[2]
        );
    });
    // 표가 없어도 마지막 단을 넘친 글은 용지 아래끝까지 그린다. 한컴 PDF도 둘째 단에 46줄을 그렸다.
    let doc = master_doc(&[format!("{COLUMNS}{}", text(20 * (41 + 46)))]);
    each_form(&doc, |format, core| {
        let lines = &line_starts(core)[0];
        assert_eq!(lines.len(), 87, "{format}");
        for (index, want) in [(40, 64000.0), (41, 0.0), (86, 72000.0)] {
            assert!(
                (lines[index].0 - want).abs() <= TOLERANCE_HU,
                "{format} {index}째 줄 {:?}",
                lines[index]
            );
        }
    });
    // 왼쪽 단에만 놓인 표는 오른쪽 단의 줄을 밀지 않는다.
    let doc = master_doc(&[
        format!("{COLUMNS}{}", text(80)),
        table("PAGE", "COLUMN", 1600, 6000, 15000),
        text(800),
    ]);
    each_form(&doc, |format, core| {
        let lines = line_starts(core);
        let right = lines[2]
            .iter()
            .position(|line| line.0 < 100.0)
            .unwrap_or_else(|| panic!("{format} 둘째 단"));
        assert_eq!(
            right, 32,
            "{format} 첫 단의 마지막 줄은 줄간격이 넘쳐도 들어간다"
        );
        assert!(
            (lines[2][right + 1].0 - 1600.0).abs() <= TOLERANCE_HU,
            "{format}"
        );
    });
}

/// 옮겨 앉은 줄을 누르거나 골라도 그 줄의 글자가 잡힌다.
#[test]
fn hit_testing_and_selection_follow_master_lines_moved_below_a_table() {
    let doc = master_doc(&[text(120), page_table(1600, 6000), text(60)]);
    each_form(&doc, |format, core| {
        for (para, lines) in line_starts(core).iter().enumerate() {
            for &(_, start) in lines {
                let (x, y, height) = caret(core, para, start);
                let hit = json(
                    &core
                        .hit_test_in_header_footer_target_native(
                            0,
                            0,
                            false,
                            MASTER,
                            x + 1.0,
                            y + height / 2.0,
                        )
                        .unwrap(),
                );
                assert_eq!(hit["paraIndex"], para, "{format} {hit}");
                assert_eq!(hit["charOffset"], start, "{format} {hit}");
            }
        }
        let lines = line_starts(core);
        let second = lines[0][1].1;
        let rects = json(
            &core
                .get_selection_rects_in_header_footer_native(
                    0,
                    false,
                    MASTER,
                    0,
                    0,
                    second - 1,
                    0,
                    second + 1,
                )
                .unwrap(),
        );
        let ys: Vec<f64> = rects
            .as_array()
            .unwrap()
            .iter()
            .map(|rect| rect["y"].as_f64().unwrap() * 75.0)
            .collect();
        assert_eq!(ys.len(), 2, "{format} {rects}");
        assert!(
            (ys[1] - ys[0] - 8166.0).abs() <= TOLERANCE_HU,
            "{format} 표를 사이에 둔 두 줄: {rects}"
        );
    });
}

/// 표를 옮기면 저장본에 적힌 줄 자리에 매이지 않고 글이 따라 움직인다.
#[test]
fn hancom_saved_master_lines_match_and_follow_a_moved_table() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/master_table_text_flow");
    for name in ["overlap.hwp", "overlap.hwpx"] {
        let mut core = DocumentCore::from_bytes(&std::fs::read(root.join(name)).unwrap()).unwrap();
        let tops = |core: &DocumentCore| -> Vec<i32> {
            line_starts(core)
                .into_iter()
                .flatten()
                .map(|line| line.0.round() as i32)
                .collect()
        };
        let expect = |got: Vec<i32>, want: &[i32]| {
            assert!(
                got.len() == want.len()
                    && got
                        .iter()
                        .zip(want)
                        .all(|(a, b)| f64::from(a - b).abs() <= TOLERANCE_HU),
                "{name}\n  엔진 {got:?}\n  한컴 {want:?}"
            );
        };
        expect(
            tops(&core),
            &[0, 8166, 9766, 11366, 12966, 14566, 16166, 17766],
        );
        // 표의 띠는 1600+283 자리에 그린 표를 감싼다.
        let found = table_tops(&core);
        assert!((found[0] - 1883.0).abs() <= TOLERANCE_HU, "{found:?}");
        // 한컴의 no-overlap 저장본과 같은 자리다.
        core.set_table_properties_by_path_native(
            0,
            rhwp::document_core::MASTER_PAGE_ROOT_PARA,
            &[(0, 0, 1), (0, 0, 0)],
            r#"{"vertOffset":6400}"#,
        )
        .unwrap();
        expect(
            tops(&core),
            &[0, 1600, 3200, 4800, 12966, 14566, 16166, 17766],
        );
    }
}
