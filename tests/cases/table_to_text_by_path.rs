//! 관계형. 표를 문자열로(한컴 표 > 표를 문자열로)를 본문 표·칸 안 표·주석 안 표에 같은 경로 API로 한다.
//! 기준: 표 자리에 줄마다 문단이 생기고 칸 사이에 구분자가 들며, 표 앞 글은 첫 줄 앞, 표 뒤 글은 끝 줄
//! 뒤에 이어지고, 셀 글자 모양을 지키며, HWP·HWPX 저장 뒤에도 남는다.
#![cfg(not(target_arch = "wasm32"))]
use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::model::paragraph::Paragraph;
use serde_json::Value;

type Path = Vec<(usize, usize, usize)>;

fn number(json: &str, key: &str) -> usize {
    serde_json::from_str::<Value>(json).unwrap()[key]
        .as_u64()
        .unwrap() as usize
}

fn path_of(json: &str) -> Path {
    let v: Value = serde_json::from_str(json).unwrap();
    v["cellPath"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            let n = |k: &str| e[k].as_u64().unwrap() as usize;
            (n("controlIndex"), n("cellIndex"), n("cellParaIndex"))
        })
        .collect()
}

/// 경로 앞 마디들이 가리키는 문단 목록(본문은 빈 경로).
fn list<'a>(
    core: &'a DocumentCore,
    para: usize,
    outer: &[(usize, usize, usize)],
) -> &'a [Paragraph] {
    let mut list: &[Paragraph] = &core.document().sections[0].paragraphs;
    let mut p = para;
    for &(ctrl, cell, cell_para) in outer {
        list = match &list[p].controls[ctrl] {
            Control::Table(t) => &t.cells[cell].paragraphs,
            Control::Footnote(n) => &n.paragraphs,
            _ => panic!("경로 마디"),
        };
        p = cell_para;
    }
    list
}

fn texts(list: &[Paragraph]) -> Vec<String> {
    list.iter().map(|p| p.text.clone()).collect()
}

/// 경로의 2×2 표 칸에 "가","나","다","라"를 넣는다.
fn fill(core: &mut DocumentCore, para: usize, table: &Path) {
    let depth = table.len() - 1;
    for (i, text) in ["가", "나", "다", "라"].into_iter().enumerate() {
        let mut path = table.clone();
        path[depth] = (table[depth].0, i, 0);
        core.insert_text_in_cell_by_path(0, para, &path, 0, text)
            .unwrap();
    }
}

fn reopened(core: &DocumentCore) -> Vec<(&'static str, DocumentCore)> {
    [
        ("HWP", core.export_hwp_native().unwrap()),
        ("HWPX", core.export_hwpx_native().unwrap()),
    ]
    .into_iter()
    .map(|(name, bytes)| (name, DocumentCore::from_bytes(&bytes).unwrap()))
    .collect()
}

/// 표 자리(표만 든 문단)가 줄마다 문단으로 바뀌고 다른 문단은 그대로인지 본다.
fn convert_and_check(mut core: DocumentCore, para: usize, table: Path) -> DocumentCore {
    let outer = table[..table.len() - 1].to_vec();
    let host = outer.last().map_or(para, |step| step.2);
    let before = texts(list(&core, para, &outer));
    assert_eq!(before[host], "", "표만 든 문단");
    let mut expected = before.clone();
    expected.splice(host..=host, ["가, 나".to_string(), "다, 라".to_string()]);
    let r = core.table_to_text_by_path(0, para, &table, ", ").unwrap();
    assert_eq!(number(&r, "paraIdx"), host + 1, "{r}");
    assert_eq!(number(&r, "charOffset"), 4, "{r}");
    let after = list(&core, para, &outer);
    assert_eq!(texts(after), expected);
    assert!(
        after
            .iter()
            .all(|p| !p.controls.iter().any(|c| matches!(c, Control::Table(_)))),
        "표가 사라진다"
    );
    assert_eq!(
        after.iter().filter(|p| p.char_count_msb).count(),
        1,
        "끝 표시"
    );
    for (name, doc) in reopened(&core) {
        assert_eq!(
            texts(list(&doc, para, &outer)),
            expected,
            "{name} 다시 열기"
        );
    }
    core
}

fn blank() -> DocumentCore {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core
}

#[test]
fn body_table_to_text_by_path() {
    let mut core = blank();
    core.insert_text_native(0, 0, 0, "앞").unwrap();
    let made = core.create_table_native(0, 0, 1, 2, 2).unwrap();
    let (para, ctrl) = (number(&made, "paraIdx"), number(&made, "controlIdx"));
    let table = vec![(ctrl, 0, 0)];
    fill(&mut core, para, &table);
    convert_and_check(core, para, table);
}

#[test]
fn nested_table_to_text_by_path() {
    let mut core = blank();
    let made = core.create_table_native(0, 0, 0, 1, 1).unwrap();
    let (para, ctrl) = (number(&made, "paraIdx"), number(&made, "controlIdx"));
    let inner = core
        .create_table_in_cell_by_path_native(0, para, &[(ctrl, 0, 0)], 0, 2, 2, None, None, true)
        .unwrap();
    let table = path_of(&inner);
    fill(&mut core, para, &table);
    let core = convert_and_check(core, para, table);
    // 바깥 표는 그대로 남는다.
    assert!(matches!(
        core.document().sections[0].paragraphs[para].controls[ctrl],
        Control::Table(_)
    ));
}

#[test]
fn footnote_table_to_text_by_path() {
    let mut core = blank();
    core.insert_text_native(0, 0, 0, "본문").unwrap();
    let note = core.insert_footnote_native(0, 0, 1).unwrap();
    let (para, ctrl) = (number(&note, "paraIdx"), number(&note, "controlIdx"));
    let note_paras = list(&core, para, &[(ctrl, 0, 0)]).len();
    let inner = core
        .create_table_in_cell_by_path_native(
            0,
            para,
            &[(ctrl, 0, note_paras - 1)],
            0,
            2,
            2,
            None,
            None,
            false,
        )
        .unwrap();
    let table = path_of(&inner);
    fill(&mut core, para, &table);
    convert_and_check(core, para, table);
}

#[test]
fn table_to_text_refuses_a_non_table_and_keeps_document() {
    let mut core = blank();
    core.insert_text_native(0, 0, 0, "글").unwrap();
    let before = core.export_hwp_native().unwrap();
    assert!(core.table_to_text_by_path(0, 0, &[(0, 0, 0)], ",").is_err());
    assert_eq!(core.export_hwp_native().unwrap(), before);
}
