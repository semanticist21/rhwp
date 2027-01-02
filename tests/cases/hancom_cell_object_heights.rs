//! 칸에 놓은 개체가 행 높이를 정하는 한컴 규칙. 한컴 2024에서 2×2 표의 첫 칸에 개체를 넣고 잰 156가지이며, 편집한
//! 화면과 저장해 다시 연 HWP·HWPX의 값이 모두 같다(2026-12-31). 개체는 한컴에서 그림과 사각형을 썼고 여기서는 그림으로
//! 넣는다. `p7-` 사례는 한 문서에서 이어서 크기를 바꾸고 옮기고 지운다.
//! 주석 갱신: 2026-12-31 KST(+09:00).
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::model::table::Table;
use rhwp::renderer::render_tree::{RenderNode, RenderNodeType};

/// 사례, 문단(`|`로 나눔), 개체(`;`로 나눔), 표 높이, 글줄의 위 끝. 개체는 배치·쪽 영역 안으로 제한·겹침 허용·세로 기준·
/// 가로 기준·세로 오프셋·가로 오프셋·위 여백·아래 여백·너비·높이·문단·글자 자리다. 마지막 칸은 개체가 둘 이상일 때
/// 한컴 PDF에서 잰 개체마다의 위 끝이다(칸 안쪽 위에서 잰 HWPUNIT, 인쇄 눈금 때문에 3쯤 크다).
const CASES: &str = include_str!("../fixtures/cell_object_heights_hancom2024.tsv");

const PNG: [u8; 65] = [
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0A, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0x00, 0x01, 0x00, 0x00,
    0x05, 0x00, 0x01, 0x0D, 0x0A, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60,
    0x82,
];

struct Object<'a> {
    wrap: &'a str,
    flow: bool,
    overlap: bool,
    vert_rel: &'a str,
    horz_rel: &'a str,
    /// 세로 오프셋, 가로 오프셋, 위 여백, 아래 여백, 너비, 높이, 문단, 글자 자리.
    numbers: [i32; 8],
}

impl<'a> Object<'a> {
    fn parse(text: &'a str) -> Self {
        let fields: Vec<&str> = text.split(' ').collect();
        let number = |index: usize| fields[index].parse().expect("수");
        Self {
            wrap: match fields[0] {
                "SQUARE" => "Square",
                "TOP_AND_BOTTOM" => "TopAndBottom",
                "BEHIND_TEXT" => "BehindText",
                "IN_FRONT_OF_TEXT" => "InFrontOfText",
                other => panic!("{other}"),
            },
            flow: fields[1] == "1",
            overlap: fields[2] == "1",
            vert_rel: relation(fields[3]),
            horz_rel: relation(fields[4]),
            numbers: std::array::from_fn(|index| number(5 + index)),
        }
    }

    fn paragraph(&self) -> usize {
        self.numbers[6] as usize
    }
}

fn relation(name: &str) -> &'static str {
    match name {
        "PARA" => "Para",
        "COLUMN" => "Column",
        "PAGE" => "Page",
        "PAPER" => "Paper",
        other => panic!("{other}"),
    }
}

/// 첫 칸에 `paragraphs`를 쓴 2×2 표(칸 16020×282). 표의 (문단, 컨트롤)을 함께 돌려준다.
fn table(paragraphs: &str) -> (DocumentCore, usize, usize) {
    let mut doc = DocumentCore::new_empty();
    doc.create_blank_document_native().expect("새 문서");
    let made = doc
        .create_table_ex_native(0, 0, 0, 2, 2, true, Some(&[16020; 2]), Some(&[282; 2]))
        .expect("표");
    let made: serde_json::Value = serde_json::from_str(&made).expect("표 자리");
    let at = |key: &str| made[key].as_u64().expect("번호") as usize;
    let (para, control) = (at("paraIdx"), at("controlIdx"));
    for (index, text) in paragraphs.split('|').enumerate() {
        if index > 0 {
            let end = paragraphs
                .split('|')
                .nth(index - 1)
                .unwrap()
                .chars()
                .count();
            doc.split_paragraph_in_cell_native(0, para, control, 0, index - 1, end, None)
                .expect("문단 나누기");
        }
        doc.insert_text_in_cell_native(0, para, control, 0, index, 0, text)
            .expect("글 넣기");
    }
    (doc, para, control)
}

fn table_at(doc: &DocumentCore, para: usize, control: usize) -> &Table {
    match &doc.document().sections[0].paragraphs[para].controls[control] {
        Control::Table(table) => table,
        _ => panic!("표가 아니다"),
    }
}

/// 첫 칸 `index`번째 문단에 놓인 그림의 컨트롤 번호.
fn pictures(doc: &DocumentCore, (para, control): (usize, usize), index: usize) -> Vec<usize> {
    let controls = &table_at(doc, para, control).cells[0].paragraphs[index].controls;
    (0..controls.len())
        .filter(|&at| matches!(controls[at], Control::Picture(_)))
        .collect()
}

fn set(doc: &mut DocumentCore, (para, control): (usize, usize), picture: usize, object: &Object) {
    let [vertical, horizontal, top, bottom, width, height, index, _] = object.numbers;
    let path = format!(r#"[{{"controlIndex":{control},"cellIndex":0,"cellParaIndex":{index}}}]"#);
    let mut apply = |props: String| {
        doc.set_cell_picture_properties_by_path_native(0, para, &path, picture, &props)
            .expect("그림 속성");
    };
    apply(format!(
        r#"{{"treatAsChar":false,"textWrap":"{}","vertRelTo":"{}","horzRelTo":"{}","vertAlign":"Top","horzAlign":"Left","restrictInPage":{},"allowOverlap":{},"width":{width},"height":{height},"outerMarginLeft":0,"outerMarginRight":0,"outerMarginTop":{top},"outerMarginBottom":{bottom},"vertOffset":{vertical},"horzOffset":{horizontal}}}"#,
        object.wrap, object.vert_rel, object.horz_rel, object.flow, object.overlap
    ));
    // 속성 명령은 칸을 벗어나는 오프셋을 칸 안으로 고치지만 한컴은 적은 값을 두고 놓을 때만 붙든다. 한컴 파일의 값을 쓴다.
    let Control::Table(table) =
        &mut doc.document_mut().sections[0].paragraphs[para].controls[control]
    else {
        unreachable!();
    };
    let Control::Picture(stored) = &mut table.cells[0].paragraphs[index as usize].controls[picture]
    else {
        unreachable!();
    };
    stored.common.vertical_offset = vertical as u32;
    stored.common.horizontal_offset = horizontal as u32;
    doc.set_cell_picture_properties_by_path_native(
        0,
        para,
        &path,
        picture,
        &format!(r#"{{"outerMarginTop":{top}}}"#),
    )
    .expect("그림 속성");
}

/// 표 높이와 첫 칸 글줄의 위 끝(같은 줄의 조각은 하나로 센다).
fn measured(doc: &DocumentCore, (para, control): (usize, usize)) -> (u32, Vec<i32>) {
    let table = table_at(doc, para, control);
    let mut tops: Vec<i32> = (table.cells[0].paragraphs.iter())
        .flat_map(|para| para.line_segs.iter().map(|line| line.vertical_pos))
        .collect();
    tops.dedup();
    (table.common.height, tops)
}

/// 첫 칸에 그린 개체의 위 끝. 사례마다 개체의 높이가 달라 높이로 짝을 찾는다.
fn drawn_tops(doc: &DocumentCore, objects: &[Object]) -> Vec<f64> {
    fn read(node: &RenderNode, cell: &mut Option<f64>, images: &mut Vec<(f64, f64)>) {
        match &node.node_type {
            RenderNodeType::TableCell(_) => {
                cell.get_or_insert(node.bbox.y);
            }
            RenderNodeType::Image(_) => images.push((node.bbox.y, node.bbox.height)),
            _ => {}
        }
        for child in &node.children {
            read(child, cell, images);
        }
    }
    let (mut cell, mut images) = (None, Vec::new());
    let page = doc.build_page_render_tree(0).expect("첫 쪽");
    read(&page.root, &mut cell, &mut images);
    let inside = cell.expect("첫 칸") * 75.0 + 141.0;
    (objects.iter())
        .filter_map(|object| {
            let height = f64::from(object.numbers[5]);
            (images.iter()).find(|image| (image.1 * 75.0 - height).abs() < 10.0)
        })
        .map(|image| image.0 * 75.0 - inside)
        .collect()
}

#[test]
fn an_object_in_a_cell_sets_the_row_height_hancom_gives() {
    let mut failures = Vec::new();
    let mut kept: Option<(&str, (DocumentCore, usize, usize))> = None;
    let mut count = 0;
    for line in CASES.lines() {
        let [case, paragraphs, objects, height, tops, drawn] =
            line.split('\t').collect::<Vec<_>>()[..]
        else {
            panic!("{line}");
        };
        count += 1;
        let objects: Vec<Object> = (objects.split(';').filter(|text| !text.is_empty()))
            .map(Object::parse)
            .collect();
        // `p7-square-a-base`부터 `p7-square-h-deleted`까지는 한 문서를 이어서 고친다.
        let sequence =
            (case.starts_with("p7-")).then(|| case.split('-').nth(1).expect("이어지는 사례"));
        let (mut doc, para, control) = match kept.take() {
            Some((name, opened)) if Some(name) == sequence => opened,
            _ => table(paragraphs),
        };
        let at = (para, control);
        if pictures(&doc, at, 0).len() > objects.len() {
            let path = format!(r#"[{{"controlIndex":{control},"cellIndex":0,"cellParaIndex":0}}]"#);
            let picture = pictures(&doc, at, 0)[0];
            doc.delete_cell_picture_control_by_path_native(0, para, &path, picture)
                .expect("그림 지우기");
        }
        for (order, object) in objects.iter().enumerate() {
            let index = object.paragraph();
            let before = (objects[..order].iter())
                .filter(|earlier| earlier.paragraph() == index)
                .count();
            if pictures(&doc, at, index).len() <= before {
                let path = [(control, 0, index)];
                doc.insert_picture_in_cell_native(
                    0,
                    para,
                    object.numbers[7] as usize,
                    &path,
                    &PNG,
                    object.numbers[4] as u32,
                    object.numbers[5] as u32,
                    1,
                    1,
                    "png",
                    "",
                    None,
                    None,
                )
                .expect("그림 넣기");
            }
        }
        for (order, object) in objects.iter().enumerate() {
            let index = object.paragraph();
            let before = (objects[..order].iter())
                .filter(|earlier| earlier.paragraph() == index)
                .count();
            let picture = pictures(&doc, at, index)[before];
            set(&mut doc, at, picture, object);
        }
        let expected = (
            height.parse::<u32>().expect("높이"),
            tops.split(' ')
                .map(|top| top.parse().expect("줄"))
                .collect::<Vec<i32>>(),
        );
        let open = |bytes: &[u8]| DocumentCore::from_bytes(bytes).expect("다시 열기");
        let hwp = open(&doc.export_hwp_native().expect("HWP"));
        let hwpx = open(&doc.export_hwpx_native().expect("HWPX"));
        for (name, doc) in [("화면", &doc), ("HWP", &hwp), ("HWPX", &hwpx)] {
            let result = measured(doc, at);
            if result != expected {
                failures.push(format!("{case} {name}: {result:?}, 한컴 {expected:?}"));
            }
            if drawn.is_empty() {
                continue;
            }
            let tops = drawn_tops(doc, &objects);
            let off = |(top, hancom): (&f64, &str)| {
                (top - hancom.parse::<f64>().expect("위 끝")).abs() > 20.0
            };
            if tops.len() != objects.len() || tops.iter().zip(drawn.split(' ')).any(off) {
                failures.push(format!("{case} {name}: 그린 자리 {tops:?}, 한컴 {drawn}"));
            }
        }
        kept = sequence.map(|name| (name, (doc, para, control)));
    }
    assert_eq!(count, 156);
    assert!(
        failures.is_empty(),
        "{}개\n{}",
        failures.len(),
        failures.join("\n")
    );
}

/// 문단 위 간격은 자리 차지 개체와 겹친다. 글은 둘 가운데 큰 만큼만 내려간다.
#[test]
fn space_before_is_not_added_to_the_object_above_the_text() {
    for (space, paragraph, height) in [
        (0, 0, 19482),
        (200, 0, 19682),
        (1000, 0, 20482),
        (200, 1, 19682),
        (1000, 1, 20482),
    ] {
        let (mut doc, para, control) = table("첫째|둘째|셋째");
        let at = (para, control);
        for index in 0..3 {
            let props = format!(r#"{{"spacingBefore":{space}}}"#);
            doc.apply_para_format_in_cell_native(0, para, control, 0, index, &props)
                .expect("문단 모양");
        }
        let before = measured(&doc, at);
        let path = [(control, 0, paragraph)];
        doc.insert_picture_in_cell_native(
            0, para, 0, &path, &PNG, 9000, 15000, 1, 1, "png", "", None, None,
        )
        .expect("그림 넣기");
        let picture = pictures(&doc, at, paragraph)[0];
        let object = format!("TOP_AND_BOTTOM 1 0 PARA PARA 0 0 0 0 9000 15000 {paragraph} 0");
        let object = Object::parse(&object);
        set(&mut doc, at, picture, &object);
        let name = format!("간격 {space} 문단 {paragraph}");
        // 둘째 줄의 빈 칸 높이 1282를 더한다.
        assert_eq!(measured(&doc, at).0, height + 1282, "{name}");
        for bytes in [doc.export_hwp_native(), doc.export_hwpx_native()] {
            let opened = DocumentCore::from_bytes(&bytes.expect("저장")).expect("다시 열기");
            assert_eq!(measured(&opened, at), measured(&doc, at), "{name}");
        }
        let path =
            format!(r#"[{{"controlIndex":{control},"cellIndex":0,"cellParaIndex":{paragraph}}}]"#);
        doc.delete_cell_picture_control_by_path_native(0, para, &path, picture)
            .expect("그림 지우기");
        assert_eq!(measured(&doc, at), before, "{name} 지움");
    }
}

/// `쪽 영역 안으로 제한`을 끈 자리 차지 표는 행 높이에 들지 않고 칸에서 잘리지도 않는다. 바깥 표를 둔 본문 문단에서 잰
/// 자리에 놓여 칸의 그림과 겹친다(한컴 2024, 2027-01-02).
#[test]
fn a_cell_table_without_the_page_limit_stands_at_the_body_paragraph() {
    // 그림 높이, 제한, 바깥 표 높이, 바깥 표의 왼쪽 위에서 잰 안쪽 표의 (왼쪽, 위).
    for (picture, limit, height, place) in [
        (0, false, 2564, (144.0, 144.0)),
        (0, true, 8694, (792.0, 420.0)),
        (45000, false, 47564, (144.0, 144.0)),
        (45000, true, 54694, (792.0, 45419.0)),
    ] {
        let (mut doc, para, control) = table("");
        let at = (para, control);
        let path = [(control, 0, 0)];
        if picture > 0 {
            doc.insert_picture_in_cell_native(
                0, para, 0, &path, &PNG, 6000, picture, 1, 1, "png", "", None, None,
            )
            .expect("그림 넣기");
            let object = format!("TOP_AND_BOTTOM 1 0 PARA PARA 0 0 0 0 6000 {picture} 0 0");
            set(&mut doc, at, 0, &Object::parse(&object));
        }
        let end = usize::from(picture > 0);
        let (widths, heights) = ([11020], [3282; 2]);
        doc.create_table_in_cell_by_path_native(
            0,
            para,
            &path,
            end,
            2,
            1,
            Some(&widths),
            Some(&heights),
            false,
        )
        .expect("안쪽 표");
        let inner = (table_at(&doc, para, control).cells[0].paragraphs[0]
            .controls
            .iter())
        .position(|control| matches!(control, Control::Table(_)))
        .expect("안쪽 표");
        let inner_path = [(control, 0, 0), (inner, 0, 0)];
        let props = format!(
            r#"{{"treatAsChar":false,"textWrap":"TopAndBottom","restrictInPage":{limit},"outerLeft":283,"outerRight":283,"outerTop":283,"outerBottom":283}}"#
        );
        doc.set_table_properties_by_path_native(0, para, &inner_path, &props)
            .expect("안쪽 표 속성");
        doc.insert_text_in_cell_by_path(0, para, &inner_path, 0, "안1")
            .expect("안쪽 글");
        let hwp = doc.export_hwp_native().expect("HWP");
        let hwpx = doc.export_hwpx_native().expect("HWPX");
        let open = |bytes: &[u8]| DocumentCore::from_bytes(bytes).expect("다시 열기");
        for (name, doc) in [("화면", doc), ("HWP", open(&hwp)), ("HWPX", open(&hwpx))] {
            let name = format!("그림 {picture} 제한 {limit} {name}");
            assert_eq!(measured(&doc, at).0, height, "{name}");
            // 글이 든 모든 칸의 아래 끝 안에 있어야 보인다.
            fn read<'a>(
                node: &'a RenderNode,
                mut clip: f64,
                tables: &mut Vec<&'a RenderNode>,
                shown: &mut bool,
            ) {
                let bottom = node.bbox.y + node.bbox.height;
                match &node.node_type {
                    RenderNodeType::Table(_) => tables.push(node),
                    RenderNodeType::TableCell(cell) if cell.clip => clip = clip.min(bottom),
                    RenderNodeType::TextRun(run) if run.text == "안1" => {
                        *shown = bottom <= clip + 0.5;
                    }
                    _ => {}
                }
                for child in &node.children {
                    read(child, clip, tables, shown);
                }
            }
            let (mut tables, mut shown) = (Vec::new(), false);
            let page = doc.build_page_render_tree(0).expect("첫 쪽");
            read(&page.root, f64::MAX, &mut tables, &mut shown);
            assert!(shown, "{name}: 안쪽 글이 잘린다");
            let [outer, inner] = tables[..] else {
                panic!("{name}: 표 {}개", tables.len());
            };
            let left = (inner.bbox.x - outer.bbox.x) * 75.0;
            let top = (inner.bbox.y - outer.bbox.y) * 75.0;
            assert!(
                (left - place.0).abs() < 20.0 && (top - place.1).abs() < 20.0,
                "{name}: {left:.0}, {top:.0}, 한컴 {place:?}"
            );
        }
    }
}

/// 그림 문단이 많은 칸의 글 한 자는 문단 수에 비례하는 시간만 쓴다. 문단마다 앞 문단을 처음부터 다시 훑으면 문단이 여덟
/// 배일 때 예순네 배가 된다.
#[test]
fn typing_in_a_cell_of_many_pictures_grows_with_the_paragraphs() {
    let typing = |count: usize| {
        let (mut doc, para, control) = table("가");
        let path = [(control, 0, 0)];
        doc.insert_picture_in_cell_native(
            0, para, 0, &path, &PNG, 3000, 1500, 1, 1, "png", "", None, None,
        )
        .expect("그림 넣기");
        let object = Object::parse("TOP_AND_BOTTOM 1 0 PARA PARA 0 0 0 0 3000 1500 0 0");
        set(&mut doc, (para, control), 0, &object);
        let body = &mut doc.document_mut().sections[0].paragraphs[para];
        let Control::Table(table) = &mut body.controls[control] else {
            unreachable!();
        };
        let paragraphs = &mut table.cells[0].paragraphs;
        *paragraphs = vec![paragraphs[0].clone(); count];
        let mut type_one = || {
            let start = std::time::Instant::now();
            doc.insert_text_in_cell_native(0, para, control, 0, 0, 0, "나")
                .expect("글 넣기");
            start.elapsed()
        };
        type_one();
        (0..3).map(|_| type_one()).min().expect("세 번")
    };
    let (few, many) = (typing(100), typing(800));
    assert!(many < few * 24, "100개 {few:?}, 800개 {many:?}");
}
