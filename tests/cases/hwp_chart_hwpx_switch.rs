//! HWP 에서 온 차트를 HWPX 로 저장하면 `<hp:ole>` 하나로 나갔다. 한컴 12.30 은 같은 차트를
//! `<hp:switch>` 안의 `<hp:chart>`(`Chart/chartN.xml`)와 대체 `<hp:ole>` 로 저장한다
//! (`tests/fixtures/hancom_chart_insert/rchart-*.hwpx`). HWPX → HWP → HWPX 로 거친 차트도 같다.
#![cfg(not(target_arch = "wasm32"))]

use std::io::Read;

use rhwp::document_core::DocumentCore;

fn fixture(name: &str) -> Vec<u8> {
    let path = format!(
        "{}/tests/fixtures/hancom_chart_insert/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

fn open(bytes: &[u8]) -> DocumentCore {
    DocumentCore::from_bytes(bytes).expect("문서 열기")
}

fn json(text: &str) -> serde_json::Value {
    serde_json::from_str(text).unwrap_or_else(|e| panic!("JSON {e}: {text}"))
}

fn part(hwpx: &[u8], name: &str) -> Option<String> {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(hwpx)).unwrap();
    let mut text = String::new();
    zip.by_name(name).ok()?.read_to_string(&mut text).unwrap();
    Some(text)
}

/// 구역 XML 의 `<hp:switch>…</hp:switch>` 에서 개체마다 다른 번호(id)와 저장소 이름을 지운 것.
/// 한컴은 저장소를 `ole1`, 우리는 `image1` 로 부른다. 한컴 12.30 은 `image1.OLE` 를 가리키는
/// 차트도 제 차트로 열고 데이터 편집을 준다(2026-12-24 MacBook).
fn switch_markup(hwpx: &[u8]) -> String {
    let section = part(hwpx, "Contents/section0.xml").expect("구역");
    let start = section.find("<hp:switch>").expect("차트 switch");
    let end = section.find("</hp:switch>").expect("switch 끝");
    let mut markup = section[start..end].to_string();
    for tag in ["<hp:chart id=\"", "<hp:ole id=\"", "binaryItemIDRef=\""] {
        let at = markup
            .find(tag)
            .unwrap_or_else(|| panic!("{tag}: {markup}"))
            + tag.len();
        let len = markup[at..].find('"').unwrap();
        markup.replace_range(at..at + len, "");
    }
    markup
}

/// 차트 하나가 두 표현(Chart 파트와 OLE 저장소)에 같은 값을 지닌다.
fn assert_one_switch_chart(hwpx: &[u8], label: &str) -> serde_json::Value {
    assert!(
        part(hwpx, "Chart/chart1.xml").is_some_and(|xml| xml.contains("chartSpace")),
        "{label}: Chart/chart1.xml"
    );
    let core = open(hwpx);
    let list = json(&core.list_charts_native().unwrap());
    let list = list.as_array().unwrap();
    assert_eq!(list.len(), 1, "{label}");
    assert!(
        list[0]["zipPart"].is_number() && list[0]["nestedCopy"].is_number(),
        "{label}: {}",
        list[0]
    );
    let data = json(&core.get_chart_data_by_index_native(0).unwrap());
    assert_eq!(data["ok"], true, "{label}: {data}");
    data
}

#[test]
fn hancom_hwp_chart_saves_as_hancom_hwpx_switch() {
    // 한컴이 같은 차트를 두 형식으로 저장한 짝: 우리가 HWP 를 HWPX 로 옮긴 차트 표기가 한컴의 HWPX 와 같다.
    for name in ["rchart-body", "rchart-cell", "rchart-fn"] {
        let hwpx = open(&fixture(&format!("{name}.hwp")))
            .export_hwpx_native()
            .expect("HWPX 저장");
        let data = assert_one_switch_chart(&hwpx, name);
        assert_eq!(data["plot"], "bar", "{name}");
        assert_eq!(
            switch_markup(&hwpx),
            switch_markup(&fixture(&format!("{name}.hwpx"))),
            "{name}"
        );
    }
}

#[test]
fn hwpx_chart_survives_hwp_and_back_and_stays_editable() {
    let edits = serde_json::json!({
        "structure": true,
        "labels": ["1분기", "2분기"],
        "series": [{"name": "매출", "values": ["10", "20.5"]}]
    })
    .to_string();
    let assert_edited = |data: &serde_json::Value, label: &str| {
        assert_eq!(
            data["labels"],
            serde_json::json!(["1분기", "2분기"]),
            "{label}"
        );
        assert_eq!(data["series"][0]["name"], "매출", "{label}");
        assert_eq!(
            data["series"][0]["values"],
            serde_json::json!(["10", "20.5"]),
            "{label}"
        );
    };
    for name in ["rchart-body.hwpx", "rchart-line.hwpx", "rchart-pie.hwpx"] {
        let source = fixture(name);
        let plot = json(&open(&source).get_chart_data_by_index_native(0).unwrap())["plot"].clone();
        let as_hwp = open(&source)
            .export_hwp_with_adapter_snapshot()
            .expect("HWP 저장");

        // HWP 로 갔다 온 차트가 원본과 같은 표기로 돌아온다.
        let back = open(&as_hwp).export_hwpx_native().expect("HWPX 저장");
        assert_eq!(assert_one_switch_chart(&back, name)["plot"], plot, "{name}");
        assert_eq!(switch_markup(&back), switch_markup(&source), "{name}");

        // 돌아온 문서에서 고친 데이터가 두 형식 저장본에 모두 남는다.
        let mut core = open(&back);
        let result = json(&core.set_chart_data_by_index_native(0, &edits).unwrap());
        assert_eq!(result["ok"], true, "{name}: {result}");
        assert_edited(
            &assert_one_switch_chart(&core.export_hwpx_native().unwrap(), name),
            name,
        );
        let hwp = open(&core.export_hwp_with_adapter_snapshot().unwrap());
        assert_edited(&json(&hwp.get_chart_data_by_index_native(0).unwrap()), name);

        // HWP 에서 고친 데이터도 HWPX 로 저장하면 Chart 파트에 실린다.
        let mut core = open(&as_hwp);
        let result = json(&core.set_chart_data_by_index_native(0, &edits).unwrap());
        assert_eq!(result["ok"], true, "{name}: {result}");
        let hwpx = core.export_hwpx_native().unwrap();
        assert_edited(&assert_one_switch_chart(&hwpx, name), name);
        assert!(
            part(&hwpx, "Chart/chart1.xml").unwrap().contains("1분기"),
            "{name}: Chart 파트의 고친 값"
        );
    }
}
