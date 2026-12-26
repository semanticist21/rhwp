//! 표를 고친 뒤 화면의 쪽 수, 표 높이, 글이 HWP와 HWPX로 저장했다 다시 연 문서와 같고 줄거나 사라지지 않는지
//! 본다. 표 높이는 한컴 12.30이 같은 편집 뒤 저장한 값과 견준다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::model::table::Table;

type At = (usize, usize, usize);

fn open(path: &str) -> DocumentCore {
    let bytes = std::fs::read(format!("{}/{path}", env!("CARGO_MANIFEST_DIR"))).unwrap();
    DocumentCore::from_bytes(&bytes).unwrap()
}

fn table(core: &DocumentCore, (section, para, control): At) -> &Table {
    match &core.document().sections[section].paragraphs[para].controls[control] {
        Control::Table(table) => table,
        _ => panic!("표가 아닙니다"),
    }
}

/// 화면, HWP 저장본, HWPX 저장본에서 읽은 값.
fn everywhere<T>(core: &DocumentCore, read: impl Fn(&DocumentCore) -> T) -> [T; 3] {
    [
        read(core),
        read(&DocumentCore::from_bytes(&core.export_hwp_native().unwrap()).unwrap()),
        read(&DocumentCore::from_bytes(&core.export_hwpx_native().unwrap()).unwrap()),
    ]
}

#[test]
fn a_table_split_over_pages_keeps_the_height_of_its_first_page() {
    // 한컴은 쪽을 넘는 표의 높이로 첫 쪽에 놓인 조각만 적고, 칸을 넣어도 그대로 둔다.
    for (path, at, height) in [
        (
            "samples/issue8501/child_product_safety_rule.hwp",
            (1, 28, 0),
            11529,
        ),
        (
            "samples/hwpx/21761835_jeonjik_exemption_table.hwpx",
            (0, 4, 0),
            61523,
        ),
    ] {
        let heights = |core: &DocumentCore| everywhere(core, |core| table(core, at).common.height);
        let (section, para, control) = at;
        let mut core = open(path);
        core.insert_table_column_native(section, para, control, 0, true)
            .unwrap();
        assert_eq!(heights(&core), [height; 3], "{path} 칸 넣기");
        let mut core = open(path);
        core.insert_text_in_cell_native(section, para, control, 0, 0, 0, "가")
            .unwrap();
        assert_eq!(heights(&core), [height; 3], "{path} 글자 넣기");
    }
}
