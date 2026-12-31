//! [#4100] 차트 숫자 데이터 native 명령 (B1 엔진축).
//!
//! 주소 지정은 기존 개체 API 와 동형이다 — `(section_idx, parent_para_idx, control_idx)`
//! 3인자(`picture.rs` 선례). **주소·타입 오류만 `Err`** 이고, 데이터 문제는 `Ok` + 부정
//! 봉투(`{"ok":false,"invalid":[…]}`)로 돌려준다. 검증기를 코어와 CLI 두 곳으로 가르지
//! 않기 위해서다 — CLI 는 이 봉투를 그대로 실어 나른다.

mod conversion;

use conversion::Kind;
use serde::Deserialize;

use crate::document_core::queries::chart_extract::{
    collect_charts, nested_chart_xml, zip_chart_xml, ChartRef, ChartSource,
};
use crate::document_core::DocumentCore;
use crate::error::HwpError;
use crate::ooxml_chart::data::{
    scan_chart_values, ChartData, ChartScanError, ChartSeries, PlotKind, SeriesAxis,
};
use crate::ooxml_chart::patch::{
    apply_chart_edits, is_safe_text, set_bubble_sizes, set_category_levels, ChartEdit, EditTarget,
    ValueEdit,
};
use crate::ooxml_chart::title::{chart_title, set_chart_title};
use crate::serializer::ole_container::replace_ole_stream;

/// 중첩 CFB 안 OOXML 차트 스트림 이름.
const OOXML_STREAM: &str = "OOXMLChartContents";

/// 부정 봉투 한 건. CLI `invalid[]` 와 같은 모양(`reason` + `message`)이다.
fn invalid(reason: &str, message: String) -> serde_json::Value {
    serde_json::json!({ "reason": reason, "message": message })
}

fn refused(reason: &str, message: String) -> String {
    serde_json::json!({ "ok": false, "invalid": [invalid(reason, message)] }).to_string()
}

/// 스캔 거부의 reason 매핑.
///
/// `chartScan` 은 "XML 자체가 깨졌다"(비 UTF-8·파싱 실패·계열 없음)이고, 비순차
/// `c:pt idx` 는 **정상 XML 의 미지원 형상**이라 별도 reason 으로 가른다 — 판정은
/// 데이터이므로 에이전트가 메시지 파싱 없이 reason 으로 분기할 수 있어야 한다.
fn scan_refusal(e: &ChartScanError) -> String {
    let reason = match e {
        ChartScanError::NonSequentialPointIndex { .. } => "nonSequentialPointIndex",
        _ => "chartScan",
    };
    refused(reason, e.to_string())
}

/// 두 표현을 같은 논리 차트로 볼 수 있는가.
///
/// 바이트 동일성은 요구하지 않는다. OOXML은 확장 속성·요소 순서 같은 편집 밖 바이트가
/// 다를 수 있으므로, B1이 주소로 삼는 계열/축/점의 `idx`와 텍스트만 비교한다. 이 계약이
/// 깨진 문서는 어느 사본을 기준으로 고쳐도 다른 사본의 의미를 덮어쓸 수 있으므로 쓴다.
///
/// [#5652] 논리 필드만 명시 비교한다 — 구조 좌표(`span`·`element_span`·`*_shape`)는 ①②의
/// 바이트 오프셋이라 같을 이유가 없고, `PartialEq` 파생을 쓰면 포맷 차이만으로 어긋난다.
/// plot 종류는 종류별 가드의 입력이라 논리 필드로 본다.
fn same_chart_data(left: &ChartData, right: &ChartData) -> bool {
    left.series.len() == right.series.len()
        && left.series.iter().zip(&right.series).all(|(left, right)| {
            left.name == right.name
                && left.axis == right.axis
                && left.plot == right.plot
                && left.labels_multi_level == right.labels_multi_level
                && left.label_levels.len() == right.label_levels.len()
                && left
                    .label_levels
                    .iter()
                    .zip(&right.label_levels)
                    .all(|(left, right)| {
                        left.len() == right.len()
                            && left.iter().zip(right).all(|(left, right)| {
                                left.idx == right.idx && left.text == right.text
                            })
                    })
                && left.labels.len() == right.labels.len()
                && left.values.len() == right.values.len()
                && left.size_texts() == right.size_texts()
                && left
                    .labels
                    .iter()
                    .zip(&right.labels)
                    .all(|(left, right)| left.idx == right.idx && left.text == right.text)
                && left
                    .values
                    .iter()
                    .zip(&right.values)
                    .all(|(left, right)| left.idx == right.idx && left.text == right.text)
        })
}

fn representation_mismatch() -> String {
    refused(
        "representationMismatch",
        "Chart/chartN.xml(①)과 OOXMLChartContents(②)의 계열·축·라벨·값이 다릅니다. \
         어느 한쪽을 기준으로 다른 사본을 덮어쓰지 않도록 아무것도 기록하지 않습니다."
            .to_string(),
    )
}

/// ①과 ②를 각각 스캔한 결과.
///
/// HWP5는 ②만 가진다. HWPX는 두 표현이 모두 있을 때만 ①을 기록할 수 있으며, 패치는
/// 각 표현의 원본 XML과 그 원본에서 얻은 byte span을 짝으로 유지한다.
struct ChartRepresentations {
    zip: Option<(Vec<u8>, ChartData)>,
    nested: Option<(Vec<u8>, ChartData)>,
}

impl ChartRepresentations {
    // 두 막대 방향은 PlotKind::Bar를 공유하므로 B3에 필요한 조건을 별도로 확인한다.
    fn convertible_type(&self) -> Option<Kind> {
        let kind = conversion::kind(&self.nested.as_ref()?.0)?;
        if let Some((xml, _)) = &self.zip {
            if conversion::kind(xml)? != kind {
                return None;
            }
        }
        Some(kind)
    }

    fn primary(&self) -> Option<(&ChartData, ChartSource)> {
        self.zip
            .as_ref()
            .map(|(_, data)| (data, ChartSource::ZipPart))
            .or_else(|| {
                self.nested
                    .as_ref()
                    .map(|(_, data)| (data, ChartSource::NestedCopy))
            })
    }

    fn nested_for_write(&self) -> Result<(&[u8], &ChartData), String> {
        self.nested
            .as_ref()
            .map(|(xml, data)| (xml.as_slice(), data))
            .ok_or_else(|| {
                refused(
                    "nestedCopyNotFound",
                    "중첩 CFB 사본을 특정하지 못했습니다 — <hp:switch> 의 fallback OLE 가 없습니다. \
                     ①만 기록하면 HWP 변환에서 편집이 사라지므로 아무것도 쓰지 않습니다."
                        .to_string(),
                )
            })
    }
}

/// 두 차트 표현을 독립적으로 읽고, 모두 존재하면 논리 데이터의 동일성을 확인한다.
fn scan_chart_representations(
    document: &crate::model::document::Document,
    chart: &ChartRef,
) -> Result<ChartRepresentations, String> {
    let zip = if chart.zip_part.is_some() {
        let xml = zip_chart_xml(document, chart).ok_or_else(|| {
            refused(
                "zipPartMissing",
                "Chart/chartN.xml(①) 슬롯이 비어 있거나 읽을 수 없습니다. ②를 ①에 복제하지 않고 \
                 아무것도 기록합니다."
                    .to_string(),
            )
        })?;
        let data = scan_chart_values(&xml).map_err(|e| scan_refusal(&e))?;
        Some((xml, data))
    } else {
        None
    };

    let nested = if chart.nested_copy.is_some() {
        let xml = nested_chart_xml(document, chart).ok_or_else(|| {
            refused(
                "nestedCopyNotFound",
                "중첩 CFB의 OOXMLChartContents(②)를 읽을 수 없습니다. ①만 기록하면 HWP 변환에서 \
                 편집이 사라지므로 아무것도 기록하지 않습니다."
                    .to_string(),
            )
        })?;
        let data = scan_chart_values(&xml).map_err(|e| scan_refusal(&e))?;
        Some((xml, data))
    } else {
        None
    };

    if let (Some((_, zip_data)), Some((_, nested_data))) = (&zip, &nested) {
        if !same_chart_data(zip_data, nested_data) {
            return Err(representation_mismatch());
        }
    }

    if zip.is_none() && nested.is_none() {
        return Err(refused(
            "chartStreamMissing",
            "차트 XML 을 읽을 수 없습니다 — 두 표현 모두 비어 있습니다.".to_string(),
        ));
    }

    Ok(ChartRepresentations { zip, nested })
}

/// 라벨을 **가진** 첫 계열의 라벨.
///
/// `series[0]` 을 무조건 보면 안 된다 — `c:cat` 이 일부 계열에만 있는 실사용 문서가 있다
/// (`samples/issue2006/1790387_prep_final_report.hwpx`: 6계열 중 5계열만 `c:cat` 보유).
/// 첫 계열을 맹신하면 라벨이 통째로 비어 CSV 가 값을 잃는다.
fn label_texts(data: &ChartData) -> Vec<&str> {
    data.series
        .iter()
        .find(|s| !s.labels.is_empty())
        .map(|s| s.labels.iter().map(|p| p.text.as_str()).collect())
        .unwrap_or_default()
}

/// 다층 카테고리의 바깥 층 — 데이터 표 왼쪽 열(가장 바깥 층)부터, 행마다 한 칸(묶음이 이어지는
/// 칸은 "")이다. 라벨을 가진 첫 계열 기준이며 다층이 아니면 비어 있다.
fn label_level_texts(data: &ChartData) -> Vec<Vec<String>> {
    let Some(series) = data.series.iter().find(|s| !s.labels.is_empty()) else {
        return Vec::new();
    };
    let rows = series.labels.len();
    series
        .label_levels
        .iter()
        .rev()
        .map(|level| {
            let mut texts = vec![String::new(); rows];
            for point in level {
                if let Some(slot) = texts.get_mut(point.idx as usize) {
                    *slot = point.text.clone();
                }
            }
            texts
        })
        .collect()
}

/// 라벨(카테고리 또는 분산형 X)이 **가진 계열들 사이에서** 같은가.
///
/// OOXML 은 계열마다 다른 라벨/X 를 허용하지만 CSV 는 한 열로 표현한다. 코퍼스는 전건
/// 일치하지만 **포맷의 보장이 아니라서** 표지를 실어 CSV 층이 거부할 수 있게 한다.
/// 라벨이 아예 없는 계열은 판정에서 뺀다 — 없는 것과 다른 것은 다르다.
fn labels_shared(data: &ChartData) -> bool {
    let head = label_texts(data);
    data.series
        .iter()
        .filter(|s| !s.labels.is_empty())
        .all(|s| {
            s.labels
                .iter()
                .map(|p| p.text.as_str())
                .eq(head.iter().copied())
        })
}

/// [#6037] `PlotKind` → 봉투 표기. OOXML 요소 이름에서 `Chart` 를 뺀 camelCase 다.
fn plot_name(kind: PlotKind) -> &'static str {
    match kind {
        PlotKind::Bar => "bar",
        PlotKind::Line => "line",
        PlotKind::Area => "area",
        PlotKind::Pie => "pie",
        PlotKind::OfPie => "ofPie",
        PlotKind::Doughnut => "doughnut",
        PlotKind::Radar => "radar",
        PlotKind::Scatter => "scatter",
        PlotKind::Bubble => "bubble",
        PlotKind::Stock => "stock",
        PlotKind::Other => "other",
    }
}

fn chart_data_json(chart: &ChartRef, data: &ChartData, source: ChartSource) -> serde_json::Value {
    let axis = match data.series.first().map(|s| s.axis) {
        Some(SeriesAxis::Scatter) => "scatter",
        _ => "category",
    };
    let labels = label_texts(data);

    serde_json::json!({
        "ok": true,
        "chart": chart.index + 1,
        "axis": axis,
        // [#6037] plot 종류 — 표면이 "이 편집이 화면에 나타나는가"를 사전에 판단할 근거다.
        // 예: 원형은 첫 계열만 그리므로 계열을 더해도 보이지 않는다(거부는 하지 않는다).
        // `axis` 와 같이 **첫 계열 기준**이다 — 코퍼스 전건이 단일 plot 이다.
        "plot": data.series.first().map(|s| plot_name(s.plot)).unwrap_or("other"),
        // 계열마다의 plot 종류. 거래량 주식형처럼 여러 종류가 섞인 차트를 표면이 알아본다.
        "plots": data.series.iter().map(|s| plot_name(s.plot)).collect::<Vec<_>>(),
        // [#6037] 캔들 장치 — 있으면 끝 계열을 바꾸는 구조 편집이 거부된다(candleAnchorBroken).
        "hasUpDownBars": data.has_up_down_bars,
        "source": match source {
            ChartSource::ZipPart => "zipPart",
            ChartSource::NestedCopy => "nestedCopy",
        },
        "representations": {
            "zipPart": chart.zip_part.is_some(),
            "nestedCopy": chart.nested_copy.is_some(),
        },
        "labelsShared": labels_shared(data),
        "labelsMultiLevel": data.series.iter().any(|s| s.labels_multi_level),
        "labels": labels,
        // 다층 카테고리의 바깥 층(데이터 표 왼쪽 열부터). `labels` 는 축에 붙은 안쪽 층이다.
        "labelLevels": label_level_texts(data),
        "series": data
            .series
            .iter()
            .map(|s| {
                let mut value = serde_json::json!({
                    "name": s.name,
                    "values": s.values.iter().map(|p| p.text.as_str()).collect::<Vec<_>>(),
                });
                if s.plot == PlotKind::Bubble {
                    value["sizes"] = serde_json::json!(s.size_texts());
                }
                value
            })
            .collect::<Vec<_>>(),
    })
}

// ---------------------------------------------------------------------------
// 쓰기 — 입력 형태와 검증
// ---------------------------------------------------------------------------

/// `set_chart_data_native` 입력.
///
/// **행렬 형태**다 — CSV 한 장과 같은 모양이라 `csv-to-chart` 가 얇아지고, 행·열 수
/// 대조 같은 검증이 코어 한 곳에만 남는다(`agent_surface_playbook` 규칙 2).
///
/// 값은 **문자열**로만 받는다. JSON 숫자로 받으면 `4.3` 이 `4.30` 으로 되쓰일 수 있어
/// 무편집 왕복의 바이트 동일이 깨진다.
///
/// [#5652] `structure: true` 면 행렬은 **목표 상태**다 — 행(점)·열(계열) 수와 계열명·라벨이
/// 차트와 달라도 되고, 치수 차이는 **위치 기반 꼬리 증감**으로 적용된다(행이 늘면 꼬리에
/// 점 추가, 줄면 꼬리 점 삭제; 계열은 마지막 계열 복제/꼬리 삭제). `false`(기본)면 B1 그대로 —
/// 개수·이름·라벨이 다르면 거부한다. 의도 없이 개수가 어긋난 입력은 여전히 사고다.
#[derive(Debug, Deserialize)]
struct ChartEdits {
    /// [#10687] 명시한 경우에만 도표 종류를 바꾼다. B1·B2의 기존 입력은 유지한다.
    #[serde(default, rename = "targetType")]
    target_type: Option<Kind>,
    /// 카테고리 라벨(분산형이면 X). `structure: false` 면 대조만 하고 분산형에서만 기록한다.
    /// `structure: true` 면 목표 라벨이다 — 행 수가 바뀌면 필수.
    #[serde(default)]
    labels: Option<Vec<String>>,
    /// 다층 카테고리의 바깥 층 — 데이터 표 왼쪽 열부터, 각 층은 행 수만큼(묶음이 이어지는 칸은 "").
    /// `structure: true` 에서만 쓴다. 빈 목록은 한 층 라벨로 되돌린다. 생략하면 지금 층을 둔다.
    #[serde(default, rename = "labelLevels")]
    label_levels: Option<Vec<Vec<String>>>,
    series: Vec<SeriesEdits>,
    /// 검증과 diff 만 하고 쓰지 않는다.
    #[serde(default, rename = "dryRun")]
    dry_run: bool,
    /// [#5652] 구조 편집 의도.
    #[serde(default)]
    structure: bool,
    /// 차트 제목(한컴 차트 데이터 편집 창의 "차트 제목"). 화면 제목과 다를 때만 쓰고, 빈 값은 지운다.
    #[serde(default)]
    title: Option<String>,
}

#[derive(Debug, Deserialize)]
struct SeriesEdits {
    /// `structure: false` 면 주면 대조만 한다. `structure: true` 면 목표 계열명이다 —
    /// 기존 계열은 다르면 바꾸고(`c:tx` 가 없으면 거부), 신설 계열은 템플릿에 이름이 있으면 필수.
    #[serde(default)]
    name: Option<String>,
    values: Vec<String>,
    /// 거품형의 크기(행마다 하나). 생략하면 지금 크기를 두고, 늘어난 행은 1이다.
    #[serde(default)]
    sizes: Option<Vec<String>>,
}

/// `<c:v>` 에 넣어도 되는 수치 표기인가.
///
/// 비유한(`inf`/`NaN`)과 빈 문자열은 수치가 아니다. 계열의 값 칸은 비워 둘 수 있어 부르는 쪽에서 가른다.
fn is_number(text: &str) -> bool {
    !text.is_empty() && text.parse::<f64>().is_ok_and(f64::is_finite)
}

/// 검증 결과 — 하나라도 있으면 **한 칸도 쓰지 않는다**.
///
/// [#5652] `structure` 로 갈린다 — 없으면 B1 의 네 거부(개수·이름·라벨)가 그대로 서고,
/// 있으면 [`validate_structure`] 가 목표 행렬의 규칙과 종류별 가드를 본다.
fn validate(data: &ChartData, edits: &ChartEdits) -> Vec<serde_json::Value> {
    let mut out = if edits.structure {
        validate_structure(data, edits)
    } else {
        validate_values(data, edits)
    };
    out.extend(validate_sizes(data, edits));
    if edits
        .title
        .as_deref()
        .is_some_and(|title| !is_safe_text(title))
    {
        out.push(invalid(
            "unsafeTitle",
            "차트 제목에는 제어 문자를 쓸 수 없습니다.".to_string(),
        ));
    }
    out
}

/// 거품 크기 검증 — 거품형에서만, 행마다 수치 하나.
fn validate_sizes(data: &ChartData, edits: &ChartEdits) -> Vec<serde_json::Value> {
    let mut out = Vec::new();
    let bubble = data.series.iter().all(|s| s.plot == PlotKind::Bubble);
    for (i, want) in edits.series.iter().enumerate() {
        let Some(sizes) = &want.sizes else {
            continue;
        };
        if !bubble {
            out.push(serde_json::json!({
                "reason": "sizesNotSupported", "series": i,
                "message": "거품형 차트에서만 크기(sizes)를 쓸 수 있습니다.",
            }));
            return out;
        }
        if sizes.len() != want.values.len() {
            out.push(serde_json::json!({
                "reason": "sizeCountMismatch", "series": i,
                "expected": want.values.len(), "actual": sizes.len(),
                "message": format!("계열 {} 의 크기 개수 {} 가 값 개수 {} 와 다릅니다.", i, sizes.len(), want.values.len()),
            }));
            continue;
        }
        let same = data.series.get(i).is_some_and(|s| s.size_texts() == *sizes);
        if same {
            continue;
        }
        for (p, text) in sizes
            .iter()
            .enumerate()
            .filter(|(_, text)| !is_number(text))
        {
            out.push(serde_json::json!({
                "reason": "notANumber", "series": i, "point": p, "value": text,
                "message": format!("계열 {} 점 {} 의 크기 `{}` 이 수치가 아닙니다.", i, p, text),
            }));
        }
    }
    out
}

/// 크기만 바꾸는 편집인지 볼 때 쓴다 — 계열·행 수가 바뀌면 다른 편집이 이미 있다.
fn sizes_changed(data: &ChartData, edits: &ChartEdits) -> bool {
    data.series.iter().zip(&edits.series).any(|(have, want)| {
        want.sizes
            .as_ref()
            .is_some_and(|sizes| have.size_texts() != *sizes)
    })
}

/// 값·행·계열 편집을 마친 거품형 XML 의 크기를 목표에 맞춘다.
fn with_sizes(xml: Vec<u8>, edits: &ChartEdits) -> Result<Vec<u8>, String> {
    let data = scan_chart_values(&xml).map_err(|e| scan_refusal(&e))?;
    let sizes: Vec<Option<Vec<String>>> = data
        .series
        .iter()
        .enumerate()
        .map(|(i, s)| {
            if s.plot != PlotKind::Bubble {
                return None;
            }
            match edits.series.get(i).and_then(|want| want.sizes.clone()) {
                Some(sizes) => Some(sizes),
                // 크기 블록이 없는 차트에 크기를 지어 넣지 않는다.
                None if s.sizes.is_empty() => None,
                // 한컴은 새로 생긴 거품의 크기를 1로 둔다.
                None if s.sizes.len() != s.values.len() => {
                    let mut sizes = s.size_texts();
                    for text in sizes.iter_mut().skip(s.sizes.len()) {
                        *text = "1".to_string();
                    }
                    Some(sizes)
                }
                None => None,
            }
        })
        .collect();
    if sizes.iter().all(Option::is_none) {
        return Ok(xml);
    }
    set_bubble_sizes(&xml, &data, &sizes).map_err(|e| refused("chartPatch", e.to_string()))
}

/// 다층 라벨을 다시 쓰는 구조 편집의 목표 바깥 층. `None` 이면 한 층 편집 경로 그대로다.
///
/// 다층 차트의 구조 편집은 바깥 층을 주지 않으면 지금 층을 그대로 둔다. 한 층 차트에 바깥 층을
/// 주면 다층으로 바뀌고, 다층 차트에 빈 목록을 주면 한 층으로 돌아간다.
fn target_levels(data: &ChartData, edits: &ChartEdits) -> Option<Vec<Vec<String>>> {
    if !edits.structure {
        return None;
    }
    let multi = data.series.iter().any(|s| s.labels_multi_level);
    match &edits.label_levels {
        Some(levels) if multi || !levels.is_empty() => Some(levels.clone()),
        None if multi => Some(label_level_texts(data)),
        _ => None,
    }
}

/// 바깥 층 편집의 검증 — 원본(다층 그대로)을 기준으로 본다.
fn validate_levels(data: &ChartData, edits: &ChartEdits) -> Vec<serde_json::Value> {
    let mut out = Vec::new();
    let current = label_level_texts(data);
    let rows = edits
        .labels
        .as_ref()
        .map_or_else(|| label_texts(data).len(), Vec::len);
    let Some(levels) = &edits.label_levels else {
        // 다층 차트의 행 수를 바꾸면서 바깥 층을 주지 않으면 새 행이 어느 묶음인지 알 수 없다.
        if edits.structure && !current.is_empty() && current[0].len() != rows {
            out.push(invalid(
                "labelLevelsRequired",
                "다층 라벨 차트의 행 수를 바꾸려면 바깥 층 라벨(labelLevels)도 같은 행 수로 주어야 합니다."
                    .to_string(),
            ));
        }
        return out;
    };
    if !edits.structure {
        out.push(invalid(
            "labelLevelsRequireStructure",
            "바깥 층 라벨(labelLevels)은 structure:true 편집에서만 바꿀 수 있습니다.".to_string(),
        ));
        return out;
    }
    let scatter = data.series.first().map(|s| s.axis) == Some(SeriesAxis::Scatter);
    if scatter && !levels.is_empty() {
        out.push(invalid(
            "labelLevelsScatter",
            "분산형 X 값은 여러 층으로 나눌 수 없습니다.".to_string(),
        ));
        return out;
    }
    for (l, level) in levels.iter().enumerate() {
        if level.len() != rows {
            out.push(serde_json::json!({
                "reason": "labelLevelCountMismatch", "level": l, "expected": rows, "actual": level.len(),
                "message": format!("바깥 층 {} 의 라벨 개수 {} 가 행 수 {} 와 다릅니다.", l, level.len(), rows),
            }));
            continue;
        }
        for (p, text) in level.iter().enumerate() {
            let unchanged = current.get(l).and_then(|c| c.get(p)) == Some(text);
            if !unchanged && !is_safe_text(text) {
                out.push(serde_json::json!({
                    "reason": "unsafeText", "level": l, "point": p, "value": text,
                    "message": format!("라벨 `{}` 에 제어 문자가 있습니다.", text),
                }));
            }
        }
    }
    out
}

/// 다층 라벨 구조 편집의 앞 단계 — 다층 라벨 블록을 한 층으로 접고 다시 읽는다. 한 층 편집
/// 경로(행·계열 증감, 라벨 치환)가 그대로 돌고, 바깥 층은 [`with_levels`] 가 끝에 다시 쓴다.
fn flattened(xml: &[u8], data: &ChartData) -> Result<(Vec<u8>, ChartData), String> {
    if !data.series.iter().any(|s| s.labels_multi_level) {
        return Ok((xml.to_vec(), data.clone()));
    }
    let flat =
        set_category_levels(xml, data, None).map_err(|e| refused("chartPatch", e.to_string()))?;
    let data = scan_chart_values(&flat).map_err(|e| scan_refusal(&e))?;
    Ok((flat, data))
}

/// 한 층 편집을 마친 XML 에 바깥 층을 쓴다. 바깥 층이 없으면(한 층 차트) 그대로다.
fn with_levels(xml: Vec<u8>, levels: Option<&[Vec<String>]>) -> Result<Vec<u8>, String> {
    let Some(levels) = levels.filter(|levels| !levels.is_empty()) else {
        return Ok(xml);
    };
    let data = scan_chart_values(&xml).map_err(|e| {
        refused(
            "selfCheckFailed",
            format!("편집 산출을 다시 읽지 못합니다 — 쓰지 않습니다: {e}"),
        )
    })?;
    let labels: Vec<String> = label_texts(&data).into_iter().map(str::to_string).collect();
    set_category_levels(&xml, &data, Some((&labels, levels)))
        .map_err(|e| refused("chartPatch", e.to_string()))
}

/// 계획한 편집·제목·바깥 층을 한 표현에 적용한다.
fn edited_xml(
    xml: &[u8],
    data: &ChartData,
    plan: &[ChartEdit],
    title: Option<&str>,
    levels: Option<&[Vec<String>]>,
    edits: &ChartEdits,
) -> Result<Vec<u8>, String> {
    let mut patched = if plan.is_empty() {
        xml.to_vec()
    } else {
        apply_chart_edits(xml, data, plan).map_err(|e| refused("chartPatch", e.to_string()))?
    };
    if data.series.iter().any(|s| s.plot == PlotKind::Bubble) {
        patched = with_sizes(patched, edits)?;
    }
    with_levels(with_title(patched, title)?, levels)
}

/// 바꿀 제목. 화면 제목과 같으면 쓰지 않는다(한컴도 칸을 고치지 않으면 제목을 쓰지 않는다).
fn title_change<'a>(xml: &[u8], edits: &'a ChartEdits) -> Option<&'a str> {
    edits
        .title
        .as_deref()
        .filter(|title| chart_title(xml).as_deref().unwrap_or("") != *title)
}

/// 값 편집을 마친 XML 에 제목을 쓴다.
fn with_title(xml: Vec<u8>, title: Option<&str>) -> Result<Vec<u8>, String> {
    let Some(title) = title else {
        return Ok(xml);
    };
    set_chart_title(&xml, title).map_err(|e| refused("chartTitle", e.to_string()))
}

/// 산출의 차트 제목이 목표와 다른가.
fn title_mismatch(xml: &[u8], title: Option<&str>) -> bool {
    title.is_some_and(|title| chart_title(xml).as_deref().unwrap_or("") != title)
}

/// 다른 계열보다 짧은 계열의 모자란 칸을 채울 수 있는 차트인가. 한컴 2024의 막대형에서 확인했다. X·크기와 짝을
/// 이루는 분산형·거품형과 주식형은 확인하지 않았다.
fn short_series_fillable(data: &ChartData) -> bool {
    data.series
        .iter()
        .all(|s| s.axis == SeriesAxis::Category && s.plot != PlotKind::Stock)
}

/// 가장 긴 계열이나 라벨의 칸 수.
fn row_count(data: &ChartData) -> usize {
    let rows = data
        .series
        .iter()
        .map(|s| s.values.len().max(s.labels.len()));
    rows.max().unwrap_or(0)
}

/// 값이 모두 빈 계열이 낀 차트는 한컴에서 깨진다(#6037 주식형 실측). 원본에 있던 것보다 늘리지 않는다.
fn emptied_series(data: &ChartData, edits: &ChartEdits) -> Option<serde_json::Value> {
    let blank = |s: &&ChartSeries| s.values.iter().all(|p| p.text.is_empty());
    let have = data.series.iter().filter(blank).count();
    let mut want = edits
        .series
        .iter()
        .enumerate()
        .filter(|(_, s)| s.values.iter().all(String::is_empty));
    want.nth(have).map(|(i, _)| {
        serde_json::json!({
            "reason": "emptySeries", "series": i,
            "message": format!("계열 {} 에는 값이 하나 이상 있어야 합니다.", i),
        })
    })
}

fn points_not_insertable(series: usize, block: &str) -> serde_json::Value {
    serde_json::json!({
        "reason": "pointsNotInsertable", "series": series, "block": block,
        "message": format!("계열 {} 의 값 블록은 캐시 구조 좌표(ptCount·삽입 앵커)가 없어 개수를 바꿀 수 없습니다.", series),
    })
}

/// B1 검증 — 구조는 바꾸지 않는다.
fn validate_values(data: &ChartData, edits: &ChartEdits) -> Vec<serde_json::Value> {
    let mut out = Vec::new();

    if edits.series.len() != data.series.len() {
        out.push(serde_json::json!({
            "reason": "seriesCountMismatch",
            "expected": data.series.len(),
            "actual": edits.series.len(),
            "message": format!(
                "계열 수 {} 가 차트의 계열 수 {} 와 다릅니다 — 계열 신설·삭제는 structure:true 로만 합니다.",
                edits.series.len(), data.series.len()
            ),
        }));
        return out; // 계열 수가 다르면 이후 대조가 무의미하다.
    }

    let scatter = data.series.first().map(|s| s.axis) == Some(SeriesAxis::Scatter);
    let fillable = short_series_fillable(data);
    let rows = row_count(data);

    for (i, (want, have)) in edits.series.iter().zip(&data.series).enumerate() {
        // 다른 계열보다 짧은 계열은 모자란 칸까지 채울 수 있다. 행 수는 그대로다.
        let fills = fillable && (have.values.len()..=rows).contains(&want.values.len());
        if want.values.len() != have.values.len() && !fills {
            out.push(serde_json::json!({
                "reason": "valueCountMismatch",
                "series": i,
                "expected": have.values.len(),
                "actual": want.values.len(),
                "message": format!(
                    "계열 {} 의 값 개수 {} 가 차트의 {} 와 다릅니다 — 점 신설·삭제는 structure:true 로만 합니다.",
                    i, want.values.len(), have.values.len()
                ),
            }));
            continue;
        }
        if let Some(name) = &want.name {
            // CSV는 `c:tx` 부재(None)와 빈 계열명(Some(""))을 구분해 표현할 수 없다.
            // B1은 계열명을 쓰지 않으므로 이 비교에서만 둘을 같은 무편집 값으로 본다.
            if have.name.as_deref().unwrap_or_default() != name {
                out.push(serde_json::json!({
                    "reason": "seriesNameMismatch",
                    "series": i,
                    "expected": have.name,
                    "actual": name,
                    "message": format!("계열 {} 의 이름이 다릅니다 — 계열명 변경은 structure:true 로만 합니다.", i),
                }));
            }
        }
        if appended_values(data, have, want).is_some() && !block_resizable(have, EditTarget::Value)
        {
            out.push(points_not_insertable(
                i,
                block_name(scatter, EditTarget::Value),
            ));
        }
        for (p, text) in want.values.iter().enumerate() {
            let same = have.values.get(p).is_some_and(|point| point.text == *text);
            if !same && !is_number(text) && !text.is_empty() {
                out.push(serde_json::json!({
                    "reason": "notANumber", "series": i, "point": p, "value": text,
                    "message": format!("계열 {} 점 {} 의 값 `{}` 이 수치가 아닙니다.", i, p, text),
                }));
            }
        }
    }

    if let Some(labels) = &edits.labels {
        validate_labels(data, labels, scatter, &mut out);
    }
    out.extend(emptied_series(data, edits));
    out
}

fn validate_labels(
    data: &ChartData,
    labels: &[String],
    scatter: bool,
    out: &mut Vec<serde_json::Value>,
) {
    // 한컴 차트 데이터 표처럼 카테고리 라벨은 한 열이다. 계열마다 라벨이 달라도 구조 편집이 넘긴 labels를
    // 라벨을 가진 모든 계열에 쓴다(편집 뒤에는 공유된다). 값만 고치는 호출은 labels를 생략한다.
    // 분산형 X는 계열마다 다른 값이 곧 데이터라, 한 X 칸을 고치면 다른 계열의 X 전체를 덮는다. 받지 않는다.
    if scatter && !labels_shared(data) {
        out.push(nonshared_x_refusal());
        return;
    }
    let mut category_reported = false;
    // 라벨이 없는 계열은 대조에서 뺀다 — 없는 것과 다른 것은 다르다.
    for (i, series) in data
        .series
        .iter()
        .enumerate()
        .filter(|(_, s)| !s.labels.is_empty())
    {
        if labels.len() != series.labels.len() {
            out.push(serde_json::json!({
                "reason": if scatter { "valueCountMismatch" } else { "categoryMismatch" },
                "series": i,
                "expected": series.labels.len(),
                "actual": labels.len(),
                "message": format!(
                    "라벨 개수 {} 가 계열 {} 의 {} 와 다릅니다 — 행 신설·삭제는 structure:true 로만 합니다.",
                    labels.len(), i, series.labels.len()
                ),
            }));
            continue;
        }
        for (p, (text, point)) in labels.iter().zip(&series.labels).enumerate() {
            if scatter {
                if text != &point.text && !is_number(text) {
                    out.push(serde_json::json!({
                        "reason": "notANumber", "series": i, "point": p, "value": text,
                        "message": format!("분산형 X `{}` 이 수치가 아닙니다.", text),
                    }));
                }
            } else if text != &point.text && !category_reported {
                // 계열마다 라벨이 다를 수 있어 모든 계열과 대조하고, 불일치는 한 번만 알린다.
                category_reported = true;
                out.push(serde_json::json!({
                    "reason": "categoryMismatch", "series": i, "point": p,
                    "expected": point.text, "actual": text,
                    "message": format!(
                        "카테고리 라벨 {} 이 다릅니다 — 라벨 변경은 structure:true 로만 합니다.", p
                    ),
                }));
                break; // 계열마다 첫 불일치로 충분하다.
            }
        }
    }
}

fn nonshared_x_refusal() -> serde_json::Value {
    serde_json::json!({
        "reason": "sharedXRequired",
        "message": "계열마다 X 값이 다른 분산형 차트는 X 열을 고칠 수 없습니다 — 계열의 Y 값만 고쳐 주세요.",
    })
}

// ---------------------------------------------------------------------------
// [#5652] 구조 편집 — 목표 행렬의 규칙과 종류별 가드
// ---------------------------------------------------------------------------

/// 계열이 라벨 블록(`c:cat`/`c:xVal`)을 가졌는가 — 점이 0개인 빈 캐시도 블록은 블록이다.
fn has_labels(series: &ChartSeries) -> bool {
    !series.labels.is_empty() || series.labels_shape.is_some()
}

/// 블록의 개수를 바꿀 수 있는가 — 삽입 앵커·`ptCount`·점 요소 구간이 있어야 한다.
fn block_resizable(series: &ChartSeries, target: EditTarget) -> bool {
    let (shape, points) = match target {
        EditTarget::Value => (&series.values_shape, &series.values),
        EditTarget::Label => (&series.labels_shape, &series.labels),
    };
    shape
        .as_ref()
        .is_some_and(|s| s.insert_at.is_some() && s.pt_count.is_some())
        && points
            .iter()
            .all(|p| p.element_span.is_some() || p.is_missing())
}

fn block_name(scatter: bool, target: EditTarget) -> &'static str {
    match (scatter, target) {
        (false, EditTarget::Value) => "val",
        (false, EditTarget::Label) => "cat",
        (true, EditTarget::Value) => "yVal",
        (true, EditTarget::Label) => "xVal",
    }
}

/// [#5652] 구조 편집 검증 — 목표 행렬이 차트에 적용 가능한가.
///
/// 순서: 행렬 모양 → 삭제 하한 → 종류별 가드 → 라벨 규칙 → 값 → 이름 → 삽입 가능성.
/// 한컴은 잘못된 구조(원형 2계열, 주식형 3계열)를 막지 않고 조용히 무시하거나 틀리게
/// 그리므로(#5447 §3-4) 여기서 fail-closed 로 막는다.
fn validate_structure(data: &ChartData, edits: &ChartEdits) -> Vec<serde_json::Value> {
    let mut out = Vec::new();
    let k = data.series.len();
    let k_new = edits.series.len();
    let scatter = data.series.first().map(|s| s.axis) == Some(SeriesAxis::Scatter);

    // 1) 행렬 모양 — 직사각형이어야 한다(CSV 동형).
    if k_new == 0 {
        out.push(serde_json::json!({
            "reason": "lastSeriesDeleteRefused", "expected": 1, "actual": 0,
            "message": "마지막 계열은 지울 수 없습니다 — 계열 0개인 차트는 다시 읽을 수 없습니다.",
        }));
        return out;
    }
    let rows = edits.series[0].values.len();
    for (i, s) in edits.series.iter().enumerate().skip(1) {
        if s.values.len() != rows {
            out.push(serde_json::json!({
                "reason": "rowCountMismatch", "series": i, "expected": rows, "actual": s.values.len(),
                "message": format!(
                    "계열 {} 의 값 개수 {} 가 계열 0 의 {} 와 다릅니다 — 행렬은 직사각형이어야 합니다.",
                    i, s.values.len(), rows
                ),
            }));
        }
    }
    if !out.is_empty() {
        return out;
    }
    if rows == 0 {
        out.push(serde_json::json!({
            "reason": "lastPointDeleteRefused", "expected": 1, "actual": 0,
            "message": "마지막 점은 지울 수 없습니다 — 점 0개인 블록은 다시 읽을 수 없습니다.",
        }));
        return out;
    }

    // 2) 종류별 가드 — 계열 수 변경.
    //
    // [#6037] 술어가 "계열 수가 바뀌는가"에서 "그리기 장치와 짝이 맞는가"로 좁혀졌다.
    // 한컴 실측 12변종이 가른 것은 개수가 아니라 둘이었다 — 값이 빈 계열이 끼는가(rhwp 는
    // `is_number` 로 애초에 못 만든다)와, 캔들 짝(첫 계열↔끝 계열)이 유지되는가.
    // 원형은 계열을 더해도 파손이 없어(첫 계열만 그린다) 가드를 두지 않는다.
    if k_new != k && data.has_up_down_bars {
        // `c:upDownBars` 는 **첫 계열과 끝 계열**을 몸통으로 삼는다(시가↔종가). 어느 쪽이든
        // 바뀌면 몸통이 엉뚱한 짝으로 다시 잡혀 캔들이 통째로 검은 박스가 된다. 중간 삽입·
        // 중간 삭제는 양끝이 그대로라 정상이다.
        //
        // 끝 쪽은 한컴 실측 2건(꼬리 삽입·꼬리 삭제)이 파손을 확인했고, 첫 쪽은 **미실측**이라
        // 장치의 동작에서 추론해 fail-closed 로 함께 막는다(#6037 S5 판정 번들에서 확인).
        let ends_kept = |old: Option<&ChartSeries>, new: Option<&SeriesEdits>| {
            // 그대로라고 볼 근거 둘 — 하나라도 서면 통과. 한쪽만 보면 각각 오탐이 난다
            // (이름만: 개명+개수변경 / 값만: 그 계열 값 편집+개수변경).
            let name_kept = match (
                old.and_then(|s| s.name.as_deref()),
                new.and_then(|s| s.name.as_deref()),
            ) {
                (Some(a), Some(b)) => a == b,
                _ => false,
            };
            let values_kept = match (old, new) {
                (Some(a), Some(b)) => a
                    .values
                    .iter()
                    .map(|p| p.text.as_str())
                    .eq(b.values.iter().map(String::as_str)),
                _ => false,
            };
            name_kept || values_kept
        };
        // 거래량 주식형은 막대(거래량) 계열이 앞에 온다 — 캔들의 첫 짝은 첫 주식 계열이다.
        let first = data
            .series
            .iter()
            .position(|s| s.plot == PlotKind::Stock)
            .unwrap_or(0);
        let broken_end = if !ends_kept(data.series.get(first), edits.series.get(first)) {
            Some(("first", data.series.get(first), edits.series.get(first)))
        } else if !ends_kept(data.series.last(), edits.series.last()) {
            Some(("last", data.series.last(), edits.series.last()))
        } else {
            None
        };
        if let Some((end, old, new)) = broken_end {
            out.push(serde_json::json!({
                "reason": "candleAnchorBroken",
                "end": end,
                "expected": old.and_then(|s| s.name.clone()),
                "actual": new.and_then(|s| s.name.clone()),
                "message": "주식형 캔들(c:upDownBars)은 첫 계열과 끝 계열을 몸통으로 삼습니다 — 어느 한쪽이 바뀌면 몸통이 엉뚱한 짝으로 다시 잡혀 캔들이 전부 검은 박스가 됩니다(#6037 한컴 실측). 새 계열은 양끝 사이에 두고, 첫·끝 계열은 지우지 마십시오.",
            }));
        }
    }
    if !out.is_empty() {
        return out;
    }

    // 3) 라벨 규칙.
    let labeled_rows_change = data
        .series
        .iter()
        .take(k_new)
        .any(|s| has_labels(s) && s.values.len() != rows);
    match &edits.labels {
        None => {
            if labeled_rows_change {
                out.push(serde_json::json!({
                    "reason": if scatter { "scatterXYMismatch" } else { "labelsRequired" },
                    "expected": rows,
                    "message": if scatter {
                        "분산형에서 행 수를 바꾸려면 X(labels)를 같은 개수로 함께 주어야 합니다 — xVal/yVal 은 동기로만 바뀝니다."
                    } else {
                        "행 수를 바꾸려면 카테고리 라벨(labels)을 목표 행 수만큼 함께 주어야 합니다."
                    },
                }));
            }
        }
        Some(labels) => {
            if labels.len() != rows {
                out.push(serde_json::json!({
                    "reason": if scatter { "scatterXYMismatch" } else { "labelCountMismatch" },
                    "expected": rows, "actual": labels.len(),
                    "message": format!(
                        "라벨 개수 {} 가 목표 행 수 {} 와 다릅니다.", labels.len(), rows
                    ),
                }));
            } else if scatter && !labels_shared(data) {
                out.push(nonshared_x_refusal());
            } else {
                // 라벨 텍스트 — 바뀌는 칸·새 칸만 본다. 계열마다 라벨이 다르면 어느 계열에서든 바뀌는 칸이다.
                let have = label_texts(data);
                for (p, text) in labels.iter().enumerate() {
                    let changed = have.get(p) != Some(&text.as_str())
                        || data
                            .series
                            .iter()
                            .take(k_new)
                            .any(|s| s.labels.get(p).is_some_and(|point| point.text != *text));
                    if !changed {
                        continue;
                    }
                    if scatter && !is_number(text) {
                        out.push(serde_json::json!({
                            "reason": "notANumber", "point": p, "value": text,
                            "message": format!("분산형 X `{}` 이 수치가 아닙니다.", text),
                        }));
                    } else if !is_safe_text(text) {
                        out.push(serde_json::json!({
                            "reason": "unsafeText", "point": p, "value": text,
                            "message": format!("라벨 `{}` 에 제어 문자가 있습니다.", text),
                        }));
                    }
                }
            }
        }
    }

    // 4) 기존 계열 — 값·이름.
    out.extend(emptied_series(data, edits));
    for (i, (want, have)) in edits.series.iter().zip(&data.series).enumerate() {
        for (p, text) in want.values.iter().enumerate() {
            match have.values.get(p) {
                Some(point) if point.text == *text => {}
                _ if text.is_empty() => {}
                Some(point) => {
                    if !is_number(text) {
                        out.push(serde_json::json!({
                            "reason": "notANumber", "series": i, "point": p, "value": text,
                            "message": format!("계열 {} 점 {} 의 값 `{}` 이 수치가 아닙니다.", i, p, text),
                        }));
                    }
                }
                None => {
                    if !is_number(text) {
                        out.push(serde_json::json!({
                            "reason": "notANumber", "series": i, "point": p, "value": text,
                            "message": format!("계열 {} 새 점 {} 의 값 `{}` 이 수치가 아닙니다.", i, p, text),
                        }));
                    }
                }
            }
        }
        if let Some(name) = &want.name {
            match &have.name {
                Some(h) if h == name => {}
                Some(_) => {
                    if !is_safe_text(name) {
                        out.push(serde_json::json!({
                            "reason": "unsafeText", "series": i, "field": "name", "value": name,
                            "message": format!("계열 {} 의 새 이름에 제어 문자가 있습니다.", i),
                        }));
                    } else if have.name_span.is_none() {
                        out.push(serde_json::json!({
                            "reason": "seriesNameNotPatchable", "series": i,
                            "message": format!("계열 {} 의 c:tx 계열명 캐시 구간을 특정하지 못했습니다.", i),
                        }));
                    }
                }
                None => {
                    // c:tx 가 없는 계열 — 빈 이름은 무편집, 그 밖은 넣을 자리가 없다.
                    if !name.is_empty() {
                        out.push(serde_json::json!({
                            "reason": "seriesNameNotPatchable", "series": i,
                            "message": format!("계열 {} 은 c:tx 계열명이 없어 이름을 넣을 자리가 없습니다.", i),
                        }));
                    }
                }
            }
        }
        // 행 수 변화 — 블록이 개수를 바꿀 수 있어야 한다.
        if have.values.len() != rows {
            if !block_resizable(have, EditTarget::Value) {
                out.push(points_not_insertable(
                    i,
                    block_name(scatter, EditTarget::Value),
                ));
            }
            if has_labels(have) && !block_resizable(have, EditTarget::Label) {
                out.push(serde_json::json!({
                    "reason": "pointsNotInsertable", "series": i, "block": block_name(scatter, EditTarget::Label),
                    "message": format!("계열 {} 의 라벨 블록은 캐시 구조 좌표(ptCount·삽입 앵커)가 없어 개수를 바꿀 수 없습니다.", i),
                }));
            }
        }
    }

    // 5) 신설 계열 — 템플릿은 마지막 계열.
    if k_new > k {
        let template = &data.series[k - 1];
        if template.idx_span.is_none() || template.order_span.is_none() {
            out.push(serde_json::json!({
                "reason": "seriesNotClonable", "series": k,
                "message": "마지막 계열의 c:idx/c:order 구간을 특정하지 못해 복제할 수 없습니다.",
            }));
        }
        for (i, want) in edits.series.iter().enumerate().skip(k) {
            match &want.name {
                Some(name) if !is_safe_text(name) => {
                    out.push(serde_json::json!({
                        "reason": "unsafeText", "series": i, "field": "name", "value": name,
                        "message": format!("신설 계열 {} 의 이름에 제어 문자가 있습니다.", i),
                    }));
                }
                Some(_) if template.name_span.is_none() => {
                    out.push(serde_json::json!({
                        "reason": "seriesNameNotPatchable", "series": i,
                        "message": format!("신설 계열 {} 에 이름을 줬지만 템플릿(마지막 계열)에 c:tx 가 없어 넣을 자리가 없습니다.", i),
                    }));
                }
                None if template.name_span.is_some() => {
                    out.push(serde_json::json!({
                        "reason": "seriesNameRequired", "series": i,
                        "message": format!("신설 계열 {} 의 이름(name)이 필요합니다 — 템플릿 계열에 이름이 있습니다.", i),
                    }));
                }
                _ => {}
            }
            for (p, text) in want.values.iter().enumerate() {
                if !is_number(text) && !text.is_empty() {
                    out.push(serde_json::json!({
                        "reason": "notANumber", "series": i, "point": p, "value": text,
                        "message": format!("신설 계열 {} 점 {} 의 값 `{}` 이 수치가 아닙니다.", i, p, text),
                    }));
                }
            }
        }
    }

    out
}

// ---------------------------------------------------------------------------
// [#6053] 정체 추론 — 비꼬리 삽입·삭제에서 계열의 정체(이름·값·스타일)를 보존한다
// ---------------------------------------------------------------------------

/// 원본 계열이 목표 열과 **같은 계열**이라고 볼 근거 — 비어 있지 않은 이름의 일치 또는
/// 값 벡터의 일치. 캔들 가드 `ends_kept` 의 이중 술어를 전 위치로 확장한 것이다.
/// 빈 이름은 근거에서 뺀다 — 이름 없는 계열끼리 전부 서로 걸려 모호해진다.
fn series_matches(orig: &ChartSeries, want: &SeriesEdits) -> bool {
    let name_match = match (orig.name.as_deref(), want.name.as_deref()) {
        (Some(a), Some(b)) => !a.is_empty() && a == b,
        _ => false,
    };
    name_match
        || (orig.values.len() == want.values.len()
            && orig
                .values
                .iter()
                .map(|p| p.text.as_str())
                .eq(want.values.iter().map(String::as_str)))
}

/// 원본↔목표 계열의 정체 대응.
enum SeriesMapping {
    /// 삽입만 — `mapping[i]` = 원본 i 의 목표 자리(단조 증가). 대응 안 된 목표 자리가 신설이다.
    InsertOnly(Vec<usize>),
    /// 삭제만 — `mapping[j]` = 목표 j 의 원본 자리(단조 증가). 대응 안 된 원본이 삭제된다.
    DeleteOnly(Vec<usize>),
}

/// 대응이 **확실할 때만** `Some` — 계열 수가 같거나, 어느 한쪽이 대응을 못 찾거나, 한 계열에
/// 둘 이상이 걸리거나(중복 이름·중복 값), 생존 계열의 상대 순서가 뒤집히면 전부 `None` 으로
/// 현행 위치 기반 경로에 맡긴다(계획 R1 — 모호하면 무조건 폴백). 대응이 서도 전부 제자리면
/// 꼬리 증감뿐이라 레거시 경로와 같다 — 그쪽이 바이트 불변 계약을 이미 갖고 있어 합류한다.
fn infer_series_mapping(data: &ChartData, edits: &ChartEdits) -> Option<SeriesMapping> {
    let k = data.series.len();
    let k_new = edits.series.len();
    if k_new > k {
        let mut mapping = Vec::with_capacity(k);
        for orig in &data.series {
            let mut js = (0..k_new).filter(|&j| series_matches(orig, &edits.series[j]));
            let j = js.next()?;
            if js.next().is_some() {
                return None;
            }
            mapping.push(j);
        }
        if mapping.windows(2).any(|w| w[0] >= w[1]) {
            return None;
        }
        if mapping.iter().enumerate().all(|(i, &j)| i == j) {
            return None;
        }
        Some(SeriesMapping::InsertOnly(mapping))
    } else if k_new < k {
        let mut mapping = Vec::with_capacity(k_new);
        for want in &edits.series {
            let mut is = (0..k).filter(|&i| series_matches(&data.series[i], want));
            let i = is.next()?;
            if is.next().is_some() {
                return None;
            }
            mapping.push(i);
        }
        if mapping.windows(2).any(|w| w[0] >= w[1]) {
            return None;
        }
        if mapping.iter().enumerate().all(|(j, &i)| i == j) {
            return None;
        }
        Some(SeriesMapping::DeleteOnly(mapping))
    } else {
        None
    }
}

/// [#6053] 정체 경로 계획 — 대응이 선 경우에만 `Some`.
///
/// 대응쌍의 값·이름·점 증감·라벨 편집은 전부 **원본 좌표**로 주소를 잡고, 신설
/// ([`ChartEdit::InsertSeries`])의 `at` 만 최종 문서 좌표, 삭제([`ChartEdit::RemoveSeries`])의
/// `at` 은 원본 좌표다 — patch 층의 계약 그대로다. 삭제되는 계열에는 어떤 편집도 걸지 않는다
/// (구간이 겹쳐 patch 가 거부한다).
fn plan_identity_edits(
    data: &ChartData,
    edits: &ChartEdits,
    scatter: bool,
) -> Option<(Vec<ChartEdit>, Vec<serde_json::Value>)> {
    let mapping = infer_series_mapping(data, edits)?;
    let mut plan = Vec::new();
    let mut changed = Vec::new();

    // (원본 i, 목표 j) 대응쌍과 신설(목표 좌표)·삭제(원본 좌표) 목록. mapping 은 단조 증가라
    // 대응 안 된 자리는 binary_search 로 가른다.
    let (pairs, inserts, removes): (Vec<(usize, usize)>, Vec<usize>, Vec<usize>) = match &mapping {
        SeriesMapping::InsertOnly(m) => (
            m.iter().copied().enumerate().collect(),
            (0..edits.series.len())
                .filter(|j| m.binary_search(j).is_err())
                .collect(),
            Vec::new(),
        ),
        SeriesMapping::DeleteOnly(m) => (
            m.iter().copied().enumerate().map(|(j, i)| (i, j)).collect(),
            Vec::new(),
            (0..data.series.len())
                .filter(|i| m.binary_search(i).is_err())
                .collect(),
        ),
    };

    for &(i, j) in &pairs {
        let have = &data.series[i];
        let want = &edits.series[j];
        let keep = want.values.len().min(have.values.len());
        for (p, (text, point)) in want.values.iter().zip(&have.values).enumerate().take(keep) {
            if text != &point.text {
                plan.push(ChartEdit::Value(ValueEdit {
                    series: i,
                    point: p,
                    target: EditTarget::Value,
                    text: text.clone(),
                }));
                changed.push(serde_json::json!({
                    "series": i, "point": p, "from": point.text, "to": text,
                }));
            }
        }
        if let Some(name) = &want.name {
            if let Some(h) = &have.name {
                if h != name {
                    plan.push(ChartEdit::SeriesName {
                        series: i,
                        text: name.clone(),
                    });
                    changed.push(serde_json::json!({
                        "op": "renameSeries", "series": i, "from": h, "to": name,
                    }));
                }
            }
        }
        if let Some(texts) = appended_values(data, have, want) {
            changed.push(serde_json::json!({
                "op": "appendPoints", "series": i, "block": block_name(scatter, EditTarget::Value),
                "before": have.values.len(), "after": have.values.len() + texts.len(),
            }));
            plan.push(ChartEdit::AppendPoints {
                series: i,
                target: EditTarget::Value,
                texts,
            });
        } else if want.values.len() < have.values.len() {
            changed.push(serde_json::json!({
                "op": "truncatePoints", "series": i, "block": block_name(scatter, EditTarget::Value),
                "before": have.values.len(), "after": want.values.len(),
            }));
            plan.push(ChartEdit::TruncatePoints {
                series: i,
                target: EditTarget::Value,
                keep: want.values.len(),
            });
        }
    }

    if let Some(labels) = &edits.labels {
        // 라벨은 **생존 계열에만** 동기 적용한다 — 삭제될 계열에 걸면 구간이 겹친다.
        for &(i, _) in &pairs {
            let series = &data.series[i];
            if !has_labels(series) {
                continue;
            }
            let keep = labels.len().min(series.labels.len());
            for (p, (text, point)) in labels.iter().zip(&series.labels).enumerate().take(keep) {
                if text != &point.text {
                    plan.push(ChartEdit::Value(ValueEdit {
                        series: i,
                        point: p,
                        target: EditTarget::Label,
                        text: text.clone(),
                    }));
                    changed.push(if scatter {
                        serde_json::json!({ "series": i, "x": p, "from": point.text, "to": text })
                    } else {
                        serde_json::json!({ "op": "relabel", "series": i, "point": p, "from": point.text, "to": text })
                    });
                }
            }
            if labels.len() > series.labels.len() {
                changed.push(serde_json::json!({
                    "op": "appendPoints", "series": i, "block": block_name(scatter, EditTarget::Label),
                    "before": series.labels.len(), "after": labels.len(),
                }));
                plan.push(ChartEdit::AppendPoints {
                    series: i,
                    target: EditTarget::Label,
                    texts: labels[series.labels.len()..].to_vec(),
                });
            } else if labels.len() < series.labels.len() {
                changed.push(serde_json::json!({
                    "op": "truncatePoints", "series": i, "block": block_name(scatter, EditTarget::Label),
                    "before": series.labels.len(), "after": labels.len(),
                }));
                plan.push(ChartEdit::TruncatePoints {
                    series: i,
                    target: EditTarget::Label,
                    keep: labels.len(),
                });
            }
        }
    }

    for &j in &inserts {
        let want = &edits.series[j];
        changed.push(serde_json::json!({
            "op": "insertSeries", "at": j, "name": want.name,
        }));
        plan.push(ChartEdit::InsertSeries {
            at: j,
            name: want.name.clone(),
            labels: edits.labels.clone(),
            values: want.values.clone(),
        });
    }
    for &i in &removes {
        changed.push(serde_json::json!({
            "op": "removeSeries", "at": i, "name": data.series[i].name,
        }));
        plan.push(ChartEdit::RemoveSeries { at: i });
    }

    Some((plan, changed))
}

/// 원본 계열의 끝 뒤에 쓸 값. 끝에 남은 빈칸은 세지 않아 그 계열은 짧은 채로 둔다. 모자란 칸을 채울 수 없는 차트의
/// 온전하던 계열은 짧아지면 다시 고치지 못하므로 빈칸도 `<c:v/>` 점으로 쓴다.
fn appended_values(
    data: &ChartData,
    have: &ChartSeries,
    want: &SeriesEdits,
) -> Option<Vec<String>> {
    let texts = want.values.get(have.values.len()..)?;
    let keeps_blanks = !short_series_fillable(data) && have.values.len() == row_count(data);
    let len = if keeps_blanks {
        texts.len()
    } else {
        texts.iter().rposition(|text| !text.is_empty())? + 1
    };
    (len > 0).then(|| texts[..len].to_vec())
}

/// 바뀐 칸·구조를 편집 목록과 `changed[]` 봉투로 만든다.
///
/// [#5652] `structure: false` 는 B1 계획(값 치환, 분산형 X)이고, `true` 는 목표 행렬과의
/// 위치 기반 diff — 겹치는 칸은 치환, 남는 행·열은 꼬리 증감, 라벨은 라벨 보유 전 계열에 동기.
///
/// [#6053] 계열 수가 바뀌는 구조 편집은 **정체 추론을 먼저** 시도한다 — 대응이 서면 비꼬리
/// 삽입·삭제를 정체 보존 연산으로 계획하고, 모호하거나 꼬리뿐이면 여기(위치 기반)로 폴백한다.
fn plan_edits(
    data: &ChartData,
    edits: &ChartEdits,
    scatter: bool,
) -> (Vec<ChartEdit>, Vec<serde_json::Value>) {
    if edits.structure {
        if let Some(result) = plan_identity_edits(data, edits, scatter) {
            return result;
        }
    }

    let mut plan = Vec::new();
    let mut changed = Vec::new();

    let k = data.series.len();
    let k_new = edits.series.len();
    let overlap = k.min(k_new);

    for (i, (want, have)) in edits.series.iter().zip(&data.series).enumerate() {
        let keep = want.values.len().min(have.values.len());
        for (p, (text, point)) in want.values.iter().zip(&have.values).enumerate().take(keep) {
            if text != &point.text {
                plan.push(ChartEdit::Value(ValueEdit {
                    series: i,
                    point: p,
                    target: EditTarget::Value,
                    text: text.clone(),
                }));
                changed.push(serde_json::json!({
                    "series": i, "point": p, "from": point.text, "to": text,
                }));
            }
        }
        if let Some(texts) = appended_values(data, have, want) {
            changed.push(serde_json::json!({
                "op": "appendPoints", "series": i, "block": block_name(scatter, EditTarget::Value),
                "before": have.values.len(), "after": have.values.len() + texts.len(),
            }));
            plan.push(ChartEdit::AppendPoints {
                series: i,
                target: EditTarget::Value,
                texts,
            });
        }
        if edits.structure {
            if let Some(name) = &want.name {
                if let Some(h) = &have.name {
                    if h != name {
                        plan.push(ChartEdit::SeriesName {
                            series: i,
                            text: name.clone(),
                        });
                        changed.push(serde_json::json!({
                            "op": "renameSeries", "series": i, "from": h, "to": name,
                        }));
                    }
                }
            }
            if want.values.len() < have.values.len() {
                changed.push(serde_json::json!({
                    "op": "truncatePoints", "series": i, "block": block_name(scatter, EditTarget::Value),
                    "before": have.values.len(), "after": want.values.len(),
                }));
                plan.push(ChartEdit::TruncatePoints {
                    series: i,
                    target: EditTarget::Value,
                    keep: want.values.len(),
                });
            }
        }
    }

    if let Some(labels) = &edits.labels {
        // B1(분산형 X)과 B2(카테고리 라벨·X) 모두 — 라벨을 가진 계열마다 동기 적용.
        let apply_labels = scatter || edits.structure;
        if apply_labels {
            for (i, series) in data.series.iter().enumerate().take(overlap) {
                if !has_labels(series) {
                    continue;
                }
                let keep = labels.len().min(series.labels.len());
                for (p, (text, point)) in labels.iter().zip(&series.labels).enumerate().take(keep) {
                    if text != &point.text {
                        plan.push(ChartEdit::Value(ValueEdit {
                            series: i,
                            point: p,
                            target: EditTarget::Label,
                            text: text.clone(),
                        }));
                        changed.push(if scatter {
                            serde_json::json!({ "series": i, "x": p, "from": point.text, "to": text })
                        } else {
                            serde_json::json!({ "op": "relabel", "series": i, "point": p, "from": point.text, "to": text })
                        });
                    }
                }
                if edits.structure {
                    if labels.len() > series.labels.len() {
                        changed.push(serde_json::json!({
                            "op": "appendPoints", "series": i, "block": block_name(scatter, EditTarget::Label),
                            "before": series.labels.len(), "after": labels.len(),
                        }));
                        plan.push(ChartEdit::AppendPoints {
                            series: i,
                            target: EditTarget::Label,
                            texts: labels[series.labels.len()..].to_vec(),
                        });
                    } else if labels.len() < series.labels.len() {
                        changed.push(serde_json::json!({
                            "op": "truncatePoints", "series": i, "block": block_name(scatter, EditTarget::Label),
                            "before": series.labels.len(), "after": labels.len(),
                        }));
                        plan.push(ChartEdit::TruncatePoints {
                            series: i,
                            target: EditTarget::Label,
                            keep: labels.len(),
                        });
                    }
                }
            }
        }
    }

    if edits.structure {
        if k_new > k {
            for (i, want) in edits.series.iter().enumerate().skip(k) {
                changed.push(serde_json::json!({
                    "op": "appendSeries", "series": i, "name": want.name,
                }));
                plan.push(ChartEdit::AppendSeries {
                    name: want.name.clone(),
                    labels: edits.labels.clone(),
                    values: want.values.clone(),
                });
            }
        } else if k_new < k {
            changed.push(serde_json::json!({
                "op": "truncateSeries", "before": k, "after": k_new,
            }));
            plan.push(ChartEdit::TruncateSeries { keep: k_new });
        }
    }

    (plan, changed)
}

/// 끝의 빈칸을 뺀 값. 점이 없는 칸과 빈 칸은 데이터 표에서 같다.
fn filled<'a, 'b>(values: &'b [&'a str]) -> &'b [&'a str] {
    let len = values.iter().rposition(|text| !text.is_empty());
    &values[..len.map_or(0, |at| at + 1)]
}

/// [#5652] 패치 산출을 다시 읽어 목표 행렬·제목과 견준다. 다르면 검사 종류와 번호만 담은
/// 진단 조각을 돌려준다(문서 값은 담지 않는다). 산출은 거절하지 않고 쓴다 — 패처와 스캐너가
/// 서로 맞는지는 테스트가 확인한다.
fn rescan(
    patched: &[u8],
    edits: &ChartEdits,
    scatter: bool,
    levels: Option<&[Vec<String>]>,
    title: Option<&str>,
) -> Result<ChartData, String> {
    let data = scan_chart_values(patched).map_err(|_| "check=unreadable".to_string())?;
    if levels.is_some_and(|levels| label_level_texts(&data) != levels) {
        return Err("check=levels".to_string());
    }
    if data.series.len() != edits.series.len() {
        return Err(format!(
            "check=series-count have={} want={}",
            data.series.len(),
            edits.series.len()
        ));
    }
    for (i, (want, have)) in edits.series.iter().zip(&data.series).enumerate() {
        let have_values: Vec<&str> = have.values.iter().map(|p| p.text.as_str()).collect();
        let want_values: Vec<&str> = want.values.iter().map(String::as_str).collect();
        if filled(&have_values) != filled(&want_values) {
            return Err(format!("check=values series={i}"));
        }
        if want
            .sizes
            .as_ref()
            .is_some_and(|sizes| have.size_texts() != *sizes)
        {
            return Err(format!("check=sizes series={i}"));
        }
        if want
            .name
            .as_ref()
            .is_some_and(|name| have.name.as_deref().unwrap_or_default() != name)
        {
            return Err(format!("check=name series={i}"));
        }
    }
    if let Some(labels) = &edits.labels {
        for (i, series) in data.series.iter().enumerate() {
            if has_labels(series)
                && !series
                    .labels
                    .iter()
                    .map(|p| p.text.as_str())
                    .eq(labels.iter().map(String::as_str))
            {
                return Err(format!(
                    "check={} series={i}",
                    if scatter { "x" } else { "labels" }
                ));
            }
        }
    }
    if title_mismatch(patched, title) {
        return Err("check=title".to_string());
    }
    Ok(data)
}

/// 차트 XML 한 벌에 편집을 적용한 새 XML 을 만든다 — 차트 넣기가 문서에 넣기 전에 쓴다.
///
/// 검증·계획·다시 읽기는 `apply_chart_edits` 와 같다. 거부는 `Err` 에 같은 부정 봉투를 싣고,
/// 다시 읽은 산출이 목표와 다르면 `diagnose` 로 한 줄을 넘긴다. 바뀐 칸이 없으면 원본 그대로다.
pub(crate) fn patched_chart_xml(
    xml: &[u8],
    edits_json: &str,
    diagnose: &dyn Fn(String),
) -> Result<Vec<u8>, String> {
    let edits: ChartEdits = serde_json::from_str(edits_json)
        .map_err(|e| refused("editsParse", format!("편집 JSON 을 읽을 수 없습니다: {e}")))?;
    let original = scan_chart_values(xml).map_err(|e| scan_refusal(&e))?;
    let levels = target_levels(&original, &edits);
    let mut invalid = validate_levels(&original, &edits);
    let (xml, data) = if levels.is_some() {
        flattened(xml, &original)?
    } else {
        (xml.to_vec(), original.clone())
    };
    invalid.extend(validate(&data, &edits));
    if !invalid.is_empty() {
        return Err(serde_json::json!({ "ok": false, "invalid": invalid }).to_string());
    }
    let scatter = data.series.first().map(|s| s.axis) == Some(SeriesAxis::Scatter);
    let (plan, _) = plan_edits(&data, &edits, scatter);
    let title = title_change(&xml, &edits);
    if plan.is_empty() && levels.is_none() && !sizes_changed(&data, &edits) {
        let titled = with_title(xml, title)?;
        if title_mismatch(&titled, title) {
            diagnose("chart-rescan-mismatch op=insert copy=single check=title".to_string());
        }
        return Ok(titled);
    }
    let patched = with_title(
        edited_xml(&xml, &data, &plan, None, levels.as_deref(), &edits)?,
        title,
    )?;
    if let Err(why) = rescan(&patched, &edits, scatter, levels.as_deref(), title) {
        diagnose(format!("chart-rescan-mismatch op=insert copy=single {why}"));
    }
    Ok(patched)
}

impl DocumentCore {
    /// 주소가 가리키는 **본문 직속** 차트를 찾는다.
    ///
    /// 컨테이너(글상자·머리말·표 셀) 안의 차트는 이 3인자 주소로 표현할 수 없다 —
    /// 그쪽은 문서 순번(`collect_charts` 의 `index`)으로 지목한다. 그림 API 와 같은
    /// 한계이며, 편집 자체는 슬롯 바이트만 건드리므로 순번 경로로는 문제없이 된다.
    fn resolve_chart_ref(
        &self,
        section_idx: usize,
        parent_para_idx: usize,
        control_idx: usize,
    ) -> Result<ChartRef, HwpError> {
        let section = self.document.sections.get(section_idx).ok_or_else(|| {
            HwpError::RenderError(format!("구역 인덱스 {} 범위 초과", section_idx))
        })?;
        let para = section.paragraphs.get(parent_para_idx).ok_or_else(|| {
            HwpError::RenderError(format!("문단 인덱스 {} 범위 초과", parent_para_idx))
        })?;
        if control_idx >= para.controls.len() {
            return Err(HwpError::RenderError(format!(
                "컨트롤 인덱스 {} 범위 초과",
                control_idx
            )));
        }

        collect_charts(&self.document)
            .into_iter()
            .find(|c| {
                c.is_top_level()
                    && c.section == section_idx
                    && c.paragraph == parent_para_idx
                    && c.control == control_idx
            })
            .ok_or_else(|| HwpError::RenderError("지정된 컨트롤이 차트가 아닙니다".to_string()))
    }

    /// 차트의 숫자 데이터를 JSON 으로 읽는다.
    ///
    /// 값은 **원본 텍스트 그대로** 싣는다(`"4.3"`) — 실수로 파싱했다가 되쓰면 표기가
    /// 달라져 무편집 왕복의 바이트 동일이 깨진다.
    pub fn get_chart_data_native(
        &self,
        section_idx: usize,
        parent_para_idx: usize,
        control_idx: usize,
    ) -> Result<String, HwpError> {
        let chart = self.resolve_chart_ref(section_idx, parent_para_idx, control_idx)?;
        Ok(self.chart_data_at(&chart))
    }

    /// 문서 순번(0-based)으로 차트 데이터를 읽는다 — CLI `--chart N` 의 뒷면.
    pub fn get_chart_data_by_index_native(&self, index: usize) -> Result<String, HwpError> {
        let charts = collect_charts(&self.document);
        let chart = charts.get(index).ok_or_else(|| {
            HwpError::RenderError(format!(
                "차트 순번 {} 범위 초과 (차트 {}개)",
                index + 1,
                charts.len()
            ))
        })?;
        Ok(self.chart_data_at(chart))
    }

    /// 문서의 모든 차트를 문서 순서로 열거한 JSON 배열을 돌려준다.
    ///
    /// 항목은 `ChartRef` 직렬화 그대로다 — 가공 층을 두지 않아야 CLI(`--chart N`)·
    /// 코어(by_index)·studio 가 같은 순번을 본다. studio 는 이 목록을 선택 컨트롤과
    /// 대조해 순번 주소를 얻는다(#4694).
    pub fn list_charts_native(&self) -> Result<String, HwpError> {
        serde_json::to_string(&collect_charts(&self.document))
            .map_err(|e| HwpError::RenderError(format!("차트 열거 직렬화 실패: {e}")))
    }

    /// 차트의 숫자 데이터를 바꾼다 — **①②에 함께 쓴다**.
    ///
    /// ①만 고치면 HWP 변환에서 조용히 사라진다(#4055 한컴 실측, #4099 의 fold 로 계약
    /// 확정). 두 표현을 특정하지 못하면 **아무것도 쓰지 않는다** — 반쪽만 새 값인 파일이
    /// 나가는 것이 최악이라, 어디에 썼는지를 `wrote[]` 로 항상 드러낸다.
    pub fn set_chart_data_native(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        control_idx: usize,
        edits_json: &str,
    ) -> Result<String, HwpError> {
        let chart = self.resolve_chart_ref(section_idx, parent_para_idx, control_idx)?;
        Ok(self.apply_chart_edits(&chart, edits_json))
    }

    /// 문서 순번(0-based)으로 차트를 바꾼다 — CLI `--chart N` 의 뒷면이자 **정본 주소**다.
    pub fn set_chart_data_by_index_native(
        &mut self,
        index: usize,
        edits_json: &str,
    ) -> Result<String, HwpError> {
        let charts = collect_charts(&self.document);
        let chart = charts
            .get(index)
            .ok_or_else(|| {
                HwpError::RenderError(format!(
                    "차트 순번 {} 범위 초과 (차트 {}개)",
                    index + 1,
                    charts.len()
                ))
            })?
            .clone();
        Ok(self.apply_chart_edits(&chart, edits_json))
    }

    fn apply_chart_edits(&mut self, chart: &ChartRef, edits_json: &str) -> String {
        let edits: ChartEdits = match serde_json::from_str(edits_json) {
            Ok(v) => v,
            Err(e) => return refused("editsParse", format!("편집 JSON 을 읽을 수 없습니다: {e}")),
        };
        let representations = match scan_chart_representations(&self.document, chart) {
            Ok(v) => v,
            Err(response) => return response,
        };
        let (original, _) = representations.primary().expect("표현 하나 이상 확인함");
        if let Err(response) = representations.nested_for_write() {
            return response;
        }
        // 다층 라벨을 다시 쓰는 편집은 라벨 블록을 한 층으로 접은 사본에서 계획·적용한다.
        let levels = target_levels(original, &edits);
        let levels_changed = levels
            .as_ref()
            .is_some_and(|levels| *levels != label_level_texts(original));
        let mut invalid = validate_levels(original, &edits);
        let prepare = |rep: &Option<(Vec<u8>, ChartData)>| match rep {
            Some((xml, data)) if levels.is_some() => flattened(xml, data).map(Some),
            other => Ok(other.clone()),
        };
        let zip = match prepare(&representations.zip) {
            Ok(v) => v,
            Err(response) => return response,
        };
        let (nested_xml, nested_data) = match prepare(&representations.nested) {
            Ok(Some(v)) => v,
            Ok(None) => unreachable!("nested_for_write 로 확인함"),
            Err(response) => return response,
        };
        let data = zip.as_ref().map_or(&nested_data, |(_, data)| data);

        invalid.extend(validate(data, &edits));
        if !invalid.is_empty() {
            return serde_json::json!({
                "ok": false, "chart": chart.index + 1, "invalid": invalid, "wrote": [],
            })
            .to_string();
        }

        let scatter = data.series.first().map(|s| s.axis) == Some(SeriesAxis::Scatter);
        let (plan, mut changed) = plan_edits(data, &edits, scatter);
        let conversion = if let Some(to) = edits.target_type {
            let Some(from) = representations.convertible_type() else {
                return refused(
                    "unsupportedChartType",
                    "이 차트의 서식과 축을 보존하면서 종류를 바꿀 수 없습니다.".to_string(),
                );
            };
            (from != to).then_some((from, to))
        } else {
            None
        };
        if let Some((from, to)) = conversion {
            changed.push(serde_json::json!({"kind":"chartType","from":from,"to":to}));
        }
        let title = title_change(&nested_xml, &edits);
        if let Some(title) = title {
            changed.push(serde_json::json!({ "target": "title", "after": title }));
        }
        let sizes_changed = sizes_changed(data, &edits);
        if sizes_changed {
            changed.push(serde_json::json!({ "target": "sizes" }));
        }
        if levels_changed {
            changed.push(serde_json::json!({ "target": "labelLevels", "after": levels }));
        }

        // 바뀐 칸이 없으면 **한 바이트도 건드리지 않는다.** 슬롯을 되쓰기만 해도
        // 중첩 CFB 재포장이 섹터 배치를 바꿔 무편집 왕복의 바이트 동일이 깨진다.
        if plan.is_empty()
            && conversion.is_none()
            && title.is_none()
            && !levels_changed
            && !sizes_changed
        {
            return serde_json::json!({
                "ok": true, "chart": chart.index + 1,
                "changedCount": 0, "changed": [], "wrote": [], "dryRun": edits.dry_run,
            })
            .to_string();
        }

        // 값 패치 후에 종류를 바꿔서 원본 기준의 편집 위치를 무효화하지 않는다.
        let patch = |xml: &[u8], data: &ChartData| -> Result<Vec<u8>, String> {
            let bytes = edited_xml(xml, data, &plan, title, levels.as_deref(), &edits)?;
            match conversion {
                Some((from, to)) => conversion::convert(&bytes, from, to).ok_or_else(|| {
                    refused(
                        "chartConversion",
                        "변환 결과의 종류와 축을 확인할 수 없습니다.".to_string(),
                    )
                }),
                None => Ok(bytes),
            }
        };
        let zip_patched = match zip.as_ref().map(|(xml, data)| patch(xml, data)).transpose() {
            Ok(bytes) => bytes,
            Err(response) => return response,
        };
        let nested_patched = match patch(&nested_xml, &nested_data) {
            Ok(bytes) => bytes,
            Err(response) => return response,
        };

        // [#5652] 산출을 다시 읽어 목표 행렬과 다르거나 ①② 가 같은 논리 차트가 아니면 진단만
        // 남긴다. 편집은 거절하지 않는다.
        let diagnose = |copy: &str, why: String| {
            self.record_diagnostic(format!(
                "chart-rescan-mismatch op=edit chart={} copy={copy} {why}",
                chart.index + 1
            ));
        };
        let nested_rescan = rescan(&nested_patched, &edits, scatter, levels.as_deref(), title)
            .inspect_err(|why| diagnose("nested", why.clone()))
            .ok();
        if let Some(zip_patched) = &zip_patched {
            let zip_rescan = rescan(zip_patched, &edits, scatter, levels.as_deref(), title)
                .inspect_err(|why| diagnose("zip", why.clone()))
                .ok();
            if let (Some(zip), Some(nested)) = (&zip_rescan, &nested_rescan) {
                if !same_chart_data(zip, nested) {
                    diagnose("pair", "check=same-data".to_string());
                }
            }
        }

        // ② 재포장을 **먼저** 시도한다. 실패하면 ①도 쓰지 않아 문서가 원형으로 남는다.
        let nested_idx = chart.nested_copy.expect("위에서 확인함");
        let nested_original = self.document.bin_data_content[nested_idx].data.load();
        let nested_new = match replace_ole_stream(&nested_original, OOXML_STREAM, &nested_patched) {
            Ok(v) => v,
            Err(e) => return refused("nestedRepack", e.to_string()),
        };

        // HWPX 붙여넣기는 XML과 대체 OLE의 공유 여부가 다를 수 있다.
        // 필요한 슬롯을 모두 확보할 수 있는지 실제 기록 전에 확인한다.
        let new_part = if let Some(zip_idx) = chart.zip_part {
            if crate::document_core::commands::bin_data_prune::count_slot_refs(
                &mut self.document,
                zip_idx,
            ) > 1
            {
                // src/parser/hwpx/mod.rs가 읽는 Chart/chart1.xml … chart64.xml 범위.
                let Some(id) = (60001..=60064)
                    .find(|id| !self.document.bin_data_content.iter().any(|c| c.id == *id))
                else {
                    return refused(
                        "chartPartLimit",
                        "새 차트 파트 번호가 없습니다.".to_string(),
                    );
                };
                Some(id)
            } else {
                None
            }
        } else {
            None
        };
        let shared_ole = crate::document_core::commands::bin_data_prune::count_slot_refs(
            &mut self.document,
            nested_idx,
        ) > 1;
        if (new_part.is_some() || shared_ole) && chart_ole_mut(&mut self.document, chart).is_none()
        {
            return refused("chartNotFound", "차트 참조가 바뀌었습니다.".to_string());
        }
        if shared_ole
            && (self.document.bin_data_content.len() >= 60000
                || self.document.next_bin_data_storage_id() == u16::MAX)
        {
            return refused(
                "chartStorageLimit",
                "대체 OLE를 분리할 저장 공간이 없습니다.".to_string(),
            );
        }
        if edits.dry_run {
            return serde_json::json!({
                "ok": true, "chart": chart.index + 1,
                "changedCount": changed.len(), "changed": changed,
                "wrote": [], "dryRun": true,
            })
            .to_string();
        }

        let mut wrote = Vec::new();
        if let (Some(zip_idx), Some(zip_patched)) = (chart.zip_part, zip_patched) {
            if let Some(id) = new_part {
                let mut part = self.document.bin_data_content[zip_idx].clone();
                part.id = id;
                part.data = zip_patched.into();
                self.document.bin_data_content.push(part);
                let ole = chart_ole_mut(&mut self.document, chart).expect("검증한 차트 참조");
                ole.bin_data_id = id.into();
                ole.chart_id_ref = Some(format!("Chart/chart{}.xml", id - 60000));
                self.document.sections[chart.section].raw_stream = None;
            } else {
                self.document.bin_data_content[zip_idx].data = zip_patched.into();
            }
            wrote.push("zipPart");
        }
        if shared_ole {
            self.move_chart_to_own_slot(chart, nested_idx, nested_new);
        } else {
            self.document.bin_data_content[nested_idx].data = nested_new.into();
        }
        wrote.push("nestedCopy");
        if (new_part.is_some() || shared_ole)
            && chart
                .container
                .first()
                .is_some_and(|step| step.kind == "master")
        {
            // 참조 번호가 바뀐 바탕쪽은 원본 레코드와 구역 정의 사본도 맞춰야 저장본이 새 칸을 가리킨다.
            self.sync_master_object_properties(chart.section)
                .expect("검증한 차트 참조");
        }

        // [#4100] `bin_data_epoch` 는 `sourceImageKey`(ImageNode)의 "id→바이트 세션 안정"
        // 전제를 지키는 키다. 이 편집이 **기존 id 의 바이트를 제자리에서 바꾸는 첫
        // 연산**이라 그 전제를 깬다 — 올려서 소비자가 그림 바이트를 다시 받게 한다.
        self.bump_bin_data_epoch();
        // [#4603 리뷰] 차트는 ImageNode 가 아니라 RawSvg 노드라 epoch 키와 무관하다 —
        // 렌더된 SVG 조각이 page_tree_cache / layer_tree_json_cache 에 소유값으로 남아,
        // 캐시가 살아 있는 한 재렌더가 옛 차트를 돌려준다. 기하 불변 편집의 관용구대로
        // (queries/field_query.rs 의 set_active_field 선례) 페이지 캐시를 통째로 비운다.
        // dry-run·거부·무변경은 위에서 조기 반환했으므로 실제로 쓴 경우에만 닿는다.
        self.invalidate_page_tree_cache();

        serde_json::json!({
            "ok": true, "chart": chart.index + 1,
            "changedCount": changed.len(), "changed": changed,
            "wrote": wrote, "dryRun": false,
        })
        .to_string()
    }

    /// 편집한 내용을 새 칸에 등록하고 이 차트만 그 칸을 가리키게 한다.
    fn move_chart_to_own_slot(&mut self, chart: &ChartRef, nested_idx: usize, bytes: Vec<u8>) {
        let source = &self.document.bin_data_content[nested_idx];
        let source_storage_id = source.id;
        let extension = source.extension.clone();
        let source_entry = self
            .document
            .doc_info
            .bin_data_list
            .iter()
            .find(|entry| entry.storage_id == source_storage_id)
            .cloned();
        // 끝에 붙은 HWPX 전용 XML 파트는 위치 대신 60000+N으로 참조한다.
        // HWP 저장 때 이 파트가 빠져도 대체 OLE의 순번이 유지되도록 그 앞에 넣는다.
        let insert_at = self
            .document
            .bin_data_content
            .iter()
            .rposition(|c| c.extension != "ooxml_chart")
            .map_or(0, |i| i + 1);
        crate::model::bin_data::register_embedded_bin_data(&mut self.document, bytes, &extension);
        self.document.bin_data_content[insert_at..].rotate_right(1);
        let position_id = insert_at as u16 + 1;
        // 새 목록 항목은 원본 칸의 형식(종류, 압축)을 따른다.
        if let (Some(source_entry), Some(entry)) = (
            source_entry,
            self.document.doc_info.bin_data_list.last_mut(),
        ) {
            let storage_id = entry.storage_id;
            *entry = source_entry;
            entry.raw_data = None;
            entry.storage_id = storage_id;
        }
        if let Some(ole) = chart_ole_mut(&mut self.document, chart) {
            if let Some(fallback) = ole.chart_switch_fallback.as_mut() {
                fallback.bin_data_id = u32::from(position_id);
            } else {
                ole.bin_data_id = u32::from(position_id);
            }
        }
        if let Some(section) = self.document.sections.get_mut(chart.section) {
            section.raw_stream = None;
        }
    }

    fn chart_data_at(&self, chart: &ChartRef) -> String {
        match scan_chart_representations(&self.document, chart) {
            Ok(representations) => {
                let (data, source) = representations.primary().expect("표현 하나 이상 확인함");
                let mut result = chart_data_json(chart, data, source);
                // 화면 제목(명시 제목 또는 자동 제목). 숨긴 제목은 null 이다.
                let xml = representations
                    .zip
                    .as_ref()
                    .or(representations.nested.as_ref())
                    .map(|(xml, _)| xml.as_slice())
                    .unwrap_or_default();
                result["title"] = chart_title(xml).into();
                if let Some(kind) = representations.convertible_type() {
                    result["convertibleType"] = serde_json::json!(kind);
                }
                result.to_string()
            }
            Err(response) => response,
        }
    }
}

/// [#9895] `ChartRef` 의 컨테이너 경로(`collect_charts` 와 같은 규칙)를 따라 차트 OLE 를 찾는다.
fn chart_ole_mut<'a>(
    doc: &'a mut crate::model::document::Document,
    chart: &ChartRef,
) -> Option<&'a mut crate::model::shape::OleShape> {
    use crate::model::control::Control;
    use crate::model::shape::ShapeObject;

    let section = doc.sections.get_mut(chart.section)?;
    // 바탕쪽 차트의 첫 컨테이너는 컨트롤이 아니라 (바탕쪽 번호, 바탕쪽 문단)이다.
    let (mut para, steps) = match chart.container.split_first() {
        Some((master, steps)) if master.kind == "master" => {
            let master_page = section.section_def.master_pages.get_mut(master.control)?;
            (master_page.paragraphs.get_mut(master.paragraph)?, steps)
        }
        _ => (
            section.paragraphs.get_mut(chart.paragraph)?,
            chart.container.as_slice(),
        ),
    };
    for step in steps {
        let control = para.controls.get_mut(step.control)?;
        let paragraphs = match (step.kind, control) {
            ("textbox", Control::Shape(shape)) => {
                &mut shape.drawing_mut()?.text_box.as_mut()?.paragraphs
            }
            ("tableCell", Control::Table(table)) => {
                &mut table.cells.get_mut(step.cell?)?.paragraphs
            }
            ("header", Control::Header(header)) => &mut header.paragraphs,
            ("footer", Control::Footer(footer)) => &mut footer.paragraphs,
            ("footnote", Control::Footnote(note)) => &mut note.paragraphs,
            ("endnote", Control::Endnote(note)) => &mut note.paragraphs,
            _ => return None,
        };
        para = paragraphs.get_mut(step.paragraph)?;
    }
    match para.controls.get_mut(chart.control)? {
        Control::Shape(shape) => match shape.as_mut() {
            ShapeObject::Ole(ole) => Some(ole.as_mut()),
            _ => None,
        },
        _ => None,
    }
}
