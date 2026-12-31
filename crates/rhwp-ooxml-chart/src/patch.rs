//! [#4100] 차트 값의 최소 diff 치환. [#5652] 구조 편집(점·계열 꼬리 삽입·삭제, 계열명·라벨)도
//! 같은 **구간→바이트열 splice** 로 한다.
//!
//! [`super::data::scan_chart_values`] 가 준 바이트 구간만 갈아끼우고 나머지 바이트는
//! 건드리지 않는다. 재직렬화를 하지 않으므로 `c:f`·`c:externalData`·`extLst`·
//! `ho:hncChartStyle` 처럼 모델이 모르는 것이 그대로 살아남는다.
//!
//! 이 층은 **기계적**이다 — 값이 수치인지, CSV 행·열 수가 맞는지, 원형에 계열을 더해도
//! 되는지 같은 의미 검증은 코어 한 곳에 둔다(검증기를 코어와 CLI 로 가르지 않는다).
//! 여기서 거부하는 것은 주소 오류·중복 지목·겹침·제어 문자가 든 텍스트·구조 좌표 부재뿐이다.
//!
//! ## 구조 편집의 형태 (#5652)
//!
//! 행렬은 목표 상태이고 치수 diff 는 **위치 기반 꼬리 증감**이다 — 점은 블록 꼬리에 붙이거나
//! 꼬리부터 지우고, 계열은 마지막 계열을 복제해 뒤에 붙이거나 꼬리부터 지운다. 그래서
//! `c:pt idx`·`c:idx`/`c:order` 재번호가 생기지 않고(항상 `0..n-1`), `c:ptCount` 재계산만 남는다.
//! 삽입은 길이 0 구간에 바이트를 놓는 것, 삭제는 구간에 빈 바이트를 놓는 것이라 값 치환과
//! 같은 단일 패스 복사로 돈다.

use super::data::{scan_chart_values, BlockShape, ChartData, ChartPoint, ChartSeries};
use std::ops::Range;

/// 무엇을 바꾸는가.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditTarget {
    /// `c:val`(분산형은 `c:yVal`) 의 값.
    Value,
    /// `c:cat` 카테고리 라벨 또는 `c:xVal` 분산형 X. [#5652] 카테고리 라벨도 캐시 텍스트
    /// 치환 대상이다 — 허용 여부(의도 플래그)는 코어가 정한다.
    Label,
}

/// 편집 한 건 — 계열 순번, 점 순번, 대상, 새 텍스트.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValueEdit {
    pub series: usize,
    pub point: usize,
    pub target: EditTarget,
    pub text: String,
}

/// [#5652] 편집 한 건 — 값 치환과 구조 편집을 한 목록에 섞어 넘긴다.
///
/// 주소는 전부 **논리 주소**(계열·점 순번)다. 바이트 구간은 적용 시점에 표현(①/②)마다
/// 따로 해석하므로, 같은 목록을 두 표현에 그대로 적용할 수 있다.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChartEdit {
    /// 기존 점의 텍스트 치환(B1).
    Value(ValueEdit),
    /// 계열명 `c:tx` 캐시 텍스트 치환. `c:tx` 가 없는 계열은 거부된다.
    SeriesName { series: usize, text: String },
    /// 블록 꼬리에 점 추가 — `<pt idx="n"><v>…</v></pt>` 를 삽입 앵커에 놓고 `ptCount` 를 늘린다.
    AppendPoints {
        series: usize,
        target: EditTarget,
        texts: Vec<String>,
    },
    /// 블록 꼬리 점 삭제 — 앞 `keep` 개만 남기고 `ptCount` 를 줄인다. `keep == 0` 은 거부.
    TruncatePoints {
        series: usize,
        target: EditTarget,
        keep: usize,
    },
    /// 마지막 계열을 복제해 뒤에 붙인다 — `c:idx`/`c:order` 는 새 위치, 이름·라벨·값을 바꿔 넣는다.
    ///
    /// `values` 는 **최종** 행 수(같은 목록의 점 증감을 반영한 뒤)와 같아야 한다. `labels` 가
    /// `None` 이면 템플릿 계열이 같은 목록에서 받는 라벨 편집을 그대로 물려받는다. `name` 이
    /// `None` 이면 템플릿 이름을 물려받는다.
    AppendSeries {
        name: Option<String>,
        labels: Option<Vec<String>>,
        values: Vec<String>,
    },
    /// 꼬리 계열 삭제 — 앞 `keep` 개만 남긴다. `keep == 0` 은 거부.
    TruncateSeries { keep: usize },
    /// [#6053] 계열을 `at` 자리(**최종 문서 기준**)에 삽입한다.
    ///
    /// 마지막 계열을 복제해 앵커(그 자리를 차지할 원본 계열의 요소 시작)에 놓되, 복제본의
    /// 계열 최상위 `c:spPr` 와 `c:marker` 안 `c:symbol` 을 **들어내** 기본 스타일(Auto 마커·
    /// 기본 선)로 되돌린다 — 한컴 편집기가 더한 계열과 같은 모양이다. 밀려나는 뒤 계열들의
    /// `c:idx`/`c:order` 는 한 칸씩 재번호된다. `labels`/`name` 규칙은
    /// [`ChartEdit::AppendSeries`] 와 같다.
    ///
    /// 같은 목록에서 [`ChartEdit::AppendSeries`]/[`ChartEdit::TruncateSeries`] 와 섞이면
    /// 거부된다 — 위치 기반 꼬리 증감과 정체 기반 재번호는 좌표계가 다르다.
    InsertSeries {
        at: usize,
        name: Option<String>,
        labels: Option<Vec<String>>,
        values: Vec<String>,
    },
    /// [#6053] `at` 계열(**원본 기준**)을 삭제한다 — 요소 구간을 비우고 뒤 계열들을 재번호한다.
    ///
    /// 혼합 금지는 [`ChartEdit::InsertSeries`] 와 같다.
    RemoveSeries { at: usize },
}

/// 치환 거부 사유. **하나라도 걸리면 한 바이트도 쓰지 않는다.**
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PatchError {
    SeriesOutOfRange {
        series: usize,
        len: usize,
    },
    PointOutOfRange {
        series: usize,
        point: usize,
        len: usize,
    },
    /// 같은 점을 두 번 지목했다.
    DuplicateTarget {
        series: usize,
        point: usize,
    },
    /// 파일에 점 요소가 없고 넣을 자리(캐시)도 찾지 못했다.
    ValueNotPatchable {
        series: usize,
        point: usize,
    },
    /// XML 에 넣을 수 없는 제어 문자가 들어 있다. `<`, `>`, `&` 는 이스케이프해 쓴다.
    UnsafeText {
        series: usize,
        point: usize,
    },
    /// 구간이 입력 바이트 밖이다 — 스캔에 쓴 XML 과 다른 바이트를 넘겼다는 뜻이다.
    SpanOutOfRange {
        series: usize,
        point: usize,
    },
    /// 두 구간이 겹친다.
    OverlappingSpans {
        series: usize,
        point: usize,
    },
    /// [#5652] 계열명 치환인데 `c:tx` 캐시 텍스트 구간이 없다.
    SeriesNameNotPatchable {
        series: usize,
    },
    /// [#5652] 계열명에 제어 문자가 있다.
    UnsafeName {
        series: usize,
    },
    /// [#5652] 블록의 개수를 바꾸려는데 구조 좌표(삽입 앵커·`ptCount`·점 요소 구간)가 없다 —
    /// 캐시가 없거나 다층 카테고리(`multiLvlStrCache`)다.
    BlockNotResizable {
        series: usize,
        target: EditTarget,
    },
    /// [#5652] 블록의 마지막 점까지 지우려 했다 — 빈 블록은 스캐너가 다시 읽지 못한다.
    EmptyBlockRefused {
        series: usize,
        target: EditTarget,
    },
    /// [#5652] 마지막 계열까지 지우려 했다 — `c:ser` 0건은 `NoSeries` 로 읽히지 않는다.
    EmptySeriesRefused,
    /// [#5652] 복제 템플릿(마지막 계열)에 `c:idx`/`c:order` 구간이 없거나 복제본을 다시 읽지 못했다.
    SeriesNotClonable {
        series: usize,
    },
    /// [#5652] 신설 계열의 라벨/값 개수가 최종 행 수와 다르다.
    LengthMismatch {
        series: usize,
        expected: usize,
        actual: usize,
    },
    /// [#5652] 구조 편집 구간(점 요소·계열 요소·`ptCount`·계열명)이 다른 편집과 겹친다 —
    /// 지울 점을 동시에 치환하거나, 같은 블록의 개수를 두 번 바꾸거나, 계열 삭제와 신설을 섞었다.
    OverlappingStructureEdits {
        series: usize,
    },
    /// [#5652] 구조 편집 구간이 입력 바이트 밖이다.
    StructureSpanOutOfRange {
        series: usize,
    },
    /// [#6053] 삽입·삭제로 자리가 밀리는 계열에 `c:idx`/`c:order` 구간이 없어 재번호할 수 없다.
    SeriesNotRenumberable {
        series: usize,
    },
}

impl std::fmt::Display for PatchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::SeriesOutOfRange { series, len } => {
                write!(f, "계열 {series} 없음 (계열 {len}개)")
            }
            Self::PointOutOfRange { series, point, len } => {
                write!(f, "계열 {series} 의 점 {point} 없음 (점 {len}개)")
            }
            Self::DuplicateTarget { series, point } => {
                write!(f, "계열 {series} 점 {point} 을 두 번 지목했다")
            }
            Self::ValueNotPatchable { series, point } => {
                write!(f, "계열 {series} 점 {point} 을 넣을 자리(캐시)가 없다")
            }
            Self::UnsafeText { series, point } => {
                write!(f, "계열 {series} 점 {point} 의 글에 제어 문자가 있다")
            }
            Self::SpanOutOfRange { series, point } => {
                write!(f, "계열 {series} 점 {point} 의 구간이 입력 밖이다")
            }
            Self::OverlappingSpans { series, point } => {
                write!(f, "계열 {series} 점 {point} 의 구간이 다른 편집과 겹친다")
            }
            Self::SeriesNameNotPatchable { series } => {
                write!(
                    f,
                    "계열 {series} 은 c:tx 계열명 캐시가 없어 이름을 바꿀 수 없다"
                )
            }
            Self::UnsafeName { series } => {
                write!(f, "계열 {series} 의 이름에 제어 문자가 있다")
            }
            Self::BlockNotResizable { series, target } => write!(
                f,
                "계열 {series} 의 {} 블록은 캐시 구조 좌표가 없어 개수를 바꿀 수 없다",
                target_name(*target)
            ),
            Self::EmptyBlockRefused { series, target } => write!(
                f,
                "계열 {series} 의 {} 블록에서 마지막 점까지 지울 수 없다",
                target_name(*target)
            ),
            Self::EmptySeriesRefused => write!(f, "마지막 계열은 지울 수 없다"),
            Self::SeriesNotClonable { series } => {
                write!(f, "계열 {series} 을 복제할 수 없다 — c:idx/c:order 구간이 없거나 복제본을 다시 읽지 못했다")
            }
            Self::LengthMismatch {
                series,
                expected,
                actual,
            } => write!(
                f,
                "계열 {series} 의 점 개수 {actual} 가 최종 행 수 {expected} 와 다르다"
            ),
            Self::OverlappingStructureEdits { series } => {
                write!(f, "계열 {series} 의 구조 편집 구간이 다른 편집과 겹친다")
            }
            Self::StructureSpanOutOfRange { series } => {
                write!(f, "계열 {series} 의 구조 편집 구간이 입력 밖이다")
            }
            Self::SeriesNotRenumberable { series } => {
                write!(
                    f,
                    "계열 {series} 의 c:idx/c:order 구간이 없어 재번호할 수 없다"
                )
            }
        }
    }
}

fn target_name(target: EditTarget) -> &'static str {
    match target {
        EditTarget::Value => "값",
        EditTarget::Label => "라벨",
    }
}

impl PatchError {
    /// 복제본(계열 0 하나짜리 조각) 안에서 난 오류를 바깥 계열 번호로 옮긴다.
    fn with_series(self, series: usize) -> Self {
        match self {
            Self::SeriesOutOfRange { len, .. } => Self::SeriesOutOfRange { series, len },
            Self::PointOutOfRange { point, len, .. } => {
                Self::PointOutOfRange { series, point, len }
            }
            Self::DuplicateTarget { point, .. } => Self::DuplicateTarget { series, point },
            Self::ValueNotPatchable { point, .. } => Self::ValueNotPatchable { series, point },
            Self::UnsafeText { point, .. } => Self::UnsafeText { series, point },
            Self::SpanOutOfRange { point, .. } => Self::SpanOutOfRange { series, point },
            Self::OverlappingSpans { point, .. } => Self::OverlappingSpans { series, point },
            Self::SeriesNameNotPatchable { .. } => Self::SeriesNameNotPatchable { series },
            Self::UnsafeName { .. } => Self::UnsafeName { series },
            Self::BlockNotResizable { target, .. } => Self::BlockNotResizable { series, target },
            Self::EmptyBlockRefused { target, .. } => Self::EmptyBlockRefused { series, target },
            Self::EmptySeriesRefused => Self::EmptySeriesRefused,
            Self::SeriesNotClonable { .. } => Self::SeriesNotClonable { series },
            Self::LengthMismatch {
                expected, actual, ..
            } => Self::LengthMismatch {
                series,
                expected,
                actual,
            },
            Self::OverlappingStructureEdits { .. } => Self::OverlappingStructureEdits { series },
            Self::StructureSpanOutOfRange { .. } => Self::StructureSpanOutOfRange { series },
            Self::SeriesNotRenumberable { .. } => Self::SeriesNotRenumberable { series },
        }
    }
}

/// `<c:v>` 에 넣을 수 있는 텍스트인가(제어 문자가 없다).
///
/// [#5652] 코어가 계열명·라벨·새 점 텍스트를 선검사할 수 있게 공개한다.
pub fn is_safe_text(text: &str) -> bool {
    !text.chars().any(char::is_control)
}

/// `<`, `>`, `&` 만 이스케이프한다(한컴 저장본도 따옴표는 그대로 둔다).
fn escaped(text: &str) -> std::borrow::Cow<'_, str> {
    quick_xml::escape::partial_escape(text)
}

/// 결정된 splice 하나 — 구간을 이 바이트열로 바꾼다. 길이 0 구간이면 삽입, 빈 바이트열이면 삭제.
struct Splice {
    span: Range<usize>,
    bytes: Vec<u8>,
    /// 계획 순서. 같은 오프셋의 삽입 여럿은 이 순서대로 놓인다.
    seq: usize,
    /// 오류 보고용 주소.
    addr: Addr,
}

/// splice 의 논리 주소.
#[derive(Clone, Copy)]
enum Addr {
    Point { series: usize, point: usize },
    Structure { series: usize },
}

impl Addr {
    fn overlap(self) -> PatchError {
        match self {
            Self::Point { series, point } => PatchError::OverlappingSpans { series, point },
            Self::Structure { series } => PatchError::OverlappingStructureEdits { series },
        }
    }
    fn out_of_range(self) -> PatchError {
        match self {
            Self::Point { series, point } => PatchError::SpanOutOfRange { series, point },
            Self::Structure { series } => PatchError::StructureSpanOutOfRange { series },
        }
    }
}

/// 정렬 + 커서 단일 패스 복사. 구간이 겹치면 거부한다.
///
/// 정렬 키는 `(start, end, seq)` — 같은 위치의 길이 0 삽입은 계획 순서를 지키고, 삽입은
/// 같은 위치에서 시작하는 치환·삭제보다 앞에 놓인다.
fn splice(xml: &[u8], mut planned: Vec<Splice>) -> Result<Vec<u8>, PatchError> {
    for p in &planned {
        if p.span.start > p.span.end || p.span.end > xml.len() {
            return Err(p.addr.out_of_range());
        }
    }
    planned.sort_by_key(|p| {
        let logical_order = if p.span.is_empty() {
            match p.addr {
                Addr::Point { point, .. } => point,
                Addr::Structure { .. } => usize::MAX,
            }
        } else {
            0
        };
        (p.span.start, p.span.end, logical_order, p.seq)
    });

    let mut out = Vec::with_capacity(xml.len());
    let mut cursor = 0usize;
    for p in &planned {
        if p.span.start < cursor {
            return Err(p.addr.overlap());
        }
        out.extend_from_slice(&xml[cursor..p.span.start]);
        out.extend_from_slice(&p.bytes);
        cursor = p.span.end;
    }
    out.extend_from_slice(&xml[cursor..]);
    Ok(out)
}

/// 편집 목록을 splice 목록으로 푼다.
struct Planner<'a> {
    xml: &'a [u8],
    data: &'a ChartData,
    edits: &'a [ChartEdit],
    splices: Vec<Splice>,
    /// 점 치환의 중복 지목 검사.
    seen: Vec<(usize, usize, EditTarget)>,
    /// 이번 목록에서 신설한 계열 수 — 다음 신설 계열의 `c:idx`/`c:order`.
    appended_series: usize,
    truncated_series: bool,
    /// [#6053] 정체 경로 삽입 — (최종 문서 기준 자리, 복제본 바이트). 앵커·재번호는
    /// [`Planner::finish`] 가 일괄 계산한다.
    inserted: Vec<(usize, Vec<u8>)>,
    /// [#6053] 정체 경로 삭제 — 원본 기준 자리.
    removed: Vec<usize>,
}

impl<'a> Planner<'a> {
    fn new(xml: &'a [u8], data: &'a ChartData, edits: &'a [ChartEdit]) -> Self {
        Self {
            xml,
            data,
            edits,
            splices: Vec::with_capacity(edits.len()),
            seen: Vec::new(),
            appended_series: 0,
            truncated_series: false,
            inserted: Vec::new(),
            removed: Vec::new(),
        }
    }

    fn push(&mut self, span: Range<usize>, bytes: Vec<u8>, addr: Addr) {
        let seq = self.splices.len();
        self.splices.push(Splice {
            span,
            bytes,
            seq,
            addr,
        });
    }

    fn series(&self, series: usize) -> Result<&'a ChartSeries, PatchError> {
        self.data
            .series
            .get(series)
            .ok_or(PatchError::SeriesOutOfRange {
                series,
                len: self.data.series.len(),
            })
    }

    fn points(series: &'a ChartSeries, target: EditTarget) -> &'a [ChartPoint] {
        match target {
            EditTarget::Value => &series.values,
            EditTarget::Label => &series.labels,
        }
    }

    fn shape(series: &'a ChartSeries, target: EditTarget) -> Option<&'a BlockShape> {
        match target {
            EditTarget::Value => series.values_shape.as_ref(),
            EditTarget::Label => series.labels_shape.as_ref(),
        }
    }

    /// 같은 목록의 점 증감을 반영한 블록의 최종 점 개수.
    fn final_len(&self, series: usize, target: EditTarget) -> Result<usize, PatchError> {
        let mut len = Self::points(self.series(series)?, target).len();
        for edit in self.edits {
            match edit {
                ChartEdit::AppendPoints {
                    series: s,
                    target: t,
                    texts,
                } if *s == series && *t == target => len += texts.len(),
                ChartEdit::TruncatePoints {
                    series: s,
                    target: t,
                    keep,
                } if *s == series && *t == target => len = *keep,
                _ => {}
            }
        }
        Ok(len)
    }

    fn add(&mut self, edit: &ChartEdit) -> Result<(), PatchError> {
        match edit {
            ChartEdit::Value(edit) => self.value(edit),
            ChartEdit::SeriesName { series, text } => self.series_name(*series, text),
            ChartEdit::AppendPoints {
                series,
                target,
                texts,
            } => self.append_points(*series, *target, texts),
            ChartEdit::TruncatePoints {
                series,
                target,
                keep,
            } => self.truncate_points(*series, *target, *keep),
            ChartEdit::AppendSeries {
                name,
                labels,
                values,
            } => self.append_series(name.as_deref(), labels.as_deref(), values),
            ChartEdit::TruncateSeries { keep } => self.truncate_series(*keep),
            ChartEdit::InsertSeries {
                at,
                name,
                labels,
                values,
            } => self.insert_series(*at, name.as_deref(), labels.as_deref(), values),
            ChartEdit::RemoveSeries { at } => self.remove_series(*at),
        }
    }

    fn value(&mut self, edit: &ValueEdit) -> Result<(), PatchError> {
        let series = self.series(edit.series)?;
        let points = Self::points(series, edit.target);
        let point = points.get(edit.point).ok_or(PatchError::PointOutOfRange {
            series: edit.series,
            point: edit.point,
            len: points.len(),
        })?;
        // 바뀌지 않은 글은 파일의 줄바꿈까지 원본 바이트 그대로 둔다.
        if edit.text != point.text && !is_safe_text(&edit.text) {
            return Err(PatchError::UnsafeText {
                series: edit.series,
                point: edit.point,
            });
        }
        let key = (edit.series, edit.point, edit.target);
        if self.seen.contains(&key) {
            return Err(PatchError::DuplicateTarget {
                series: edit.series,
                point: edit.point,
            });
        }
        self.seen.push(key);
        if point.is_missing() {
            if edit.text.is_empty() {
                return Ok(());
            }
            let at = points[edit.point + 1..]
                .iter()
                .find_map(|point| point.element_span.as_ref().map(|span| span.start))
                .or_else(|| Self::shape(series, edit.target).and_then(|shape| shape.insert_at))
                .ok_or(PatchError::ValueNotPatchable {
                    series: edit.series,
                    point: edit.point,
                })?;
            let mut element = point_element(&series.prefix, edit.point, &edit.text);
            if edit.target == EditTarget::Value && self.general_format(series, at) {
                element = with_general_format(&element);
            }
            self.push(
                at..at,
                element.into_bytes(),
                Addr::Point {
                    series: edit.series,
                    point: edit.point,
                },
            );
            return Ok(());
        }
        let (span, bytes) = if let Some(blank) = point.blank_span.clone() {
            if edit.text.is_empty() {
                return Ok(());
            }
            // 빈 요소 `<c:v/>` 만 바꿔 점의 속성은 한컴처럼 그대로 둔다.
            let (p, text) = (&series.prefix, escaped(&edit.text));
            (blank, format!("<{p}v>{text}</{p}v>").into_bytes())
        } else if let (true, EditTarget::Value, Some(span)) = (
            edit.text.is_empty() && !point.text.is_empty(),
            edit.target,
            point.element_span.clone(),
        ) {
            // 한컴 2024는 지운 값 칸의 점을 두고 `<c:v/>`로 비운다. 점 개수와 `c:f`는 그대로다.
            let open = self
                .xml
                .get(span.clone())
                .and_then(|raw| std::str::from_utf8(raw).ok())
                .and_then(|raw| open_tag_end(raw).map(|end| &raw[..=end]))
                .ok_or(PatchError::ValueNotPatchable {
                    series: edit.series,
                    point: edit.point,
                })?;
            let p = &series.prefix;
            let mut element = format!("{open}<{p}v/></{p}pt>");
            if !open.contains("formatCode") && self.general_format(series, span.start) {
                element = with_general_format(&element);
            }
            (span, element.into_bytes())
        } else {
            let span = point.span.clone().ok_or(PatchError::ValueNotPatchable {
                series: edit.series,
                point: edit.point,
            })?;
            // 바뀌지 않은 글은 원본 표기(`&#38;` 등)를 그대로 둔다.
            let bytes = match self.xml.get(span.clone()) {
                Some(raw) if edit.text == point.text => raw.to_vec(),
                _ => escaped(&edit.text).as_bytes().to_vec(),
            };
            (span, bytes)
        };
        self.push(
            span,
            bytes,
            Addr::Point {
                series: edit.series,
                point: edit.point,
            },
        );
        Ok(())
    }

    /// `at` 앞에 적힌 값 캐시의 표시 형식이 일반인가. 한컴 2024는 채우거나 지운 값 칸의 점에 표시 형식을
    /// 적는데, 캐시의 형식이 일반이 아니면 화면 표기가 달라지지 않게 적지 않는다.
    fn general_format(&self, series: &ChartSeries, at: usize) -> bool {
        series
            .values_shape
            .as_ref()
            .and_then(|shape| self.xml.get(shape.element_span.start..at))
            .and_then(|head| std::str::from_utf8(head).ok())
            .is_some_and(|head| head.contains("formatCode>General</"))
    }

    fn series_name(&mut self, series: usize, text: &str) -> Result<(), PatchError> {
        let s = self.series(series)?;
        let span = s
            .name_span
            .clone()
            .ok_or(PatchError::SeriesNameNotPatchable { series })?;
        if !is_safe_text(text) {
            return Err(PatchError::UnsafeName { series });
        }
        self.push(
            span,
            escaped(text).as_bytes().to_vec(),
            Addr::Structure { series },
        );
        Ok(())
    }

    /// 블록의 `ptCount` 속성값을 `count` 로 치환하는 splice.
    fn recount(
        &mut self,
        series: usize,
        shape: &BlockShape,
        count: usize,
        target: EditTarget,
    ) -> Result<(), PatchError> {
        let pt_count = shape
            .pt_count
            .as_ref()
            .ok_or(PatchError::BlockNotResizable { series, target })?;
        self.push(
            pt_count.span.clone(),
            count.to_string().into_bytes(),
            Addr::Structure { series },
        );
        Ok(())
    }

    fn append_points(
        &mut self,
        series: usize,
        target: EditTarget,
        texts: &[String],
    ) -> Result<(), PatchError> {
        let s = self.series(series)?;
        let shape =
            Self::shape(s, target).ok_or(PatchError::BlockNotResizable { series, target })?;
        let at = shape
            .insert_at
            .ok_or(PatchError::BlockNotResizable { series, target })?;
        if shape.pt_count.is_none() {
            return Err(PatchError::BlockNotResizable { series, target });
        }
        let n_old = Self::points(s, target).len();
        // 다른 계열보다 짧은 계열에서 이 줄 앞은 새 행이 아니라 없던 값 칸이다.
        let rows = match target {
            EditTarget::Value if self.general_format(s, at) => self
                .data
                .series
                .iter()
                .map(|s| s.values.len().max(s.labels.len()))
                .max(),
            _ => None,
        }
        .unwrap_or(0);
        let mut bytes = Vec::new();
        for (i, text) in texts.iter().enumerate() {
            if !is_safe_text(text) {
                return Err(PatchError::UnsafeText {
                    series,
                    point: n_old + i,
                });
            }
            // 비워 둔 값 칸은 점 없이 자리만 센다.
            if target == EditTarget::Value && text.is_empty() {
                continue;
            }
            let mut element = point_element(&s.prefix, n_old + i, text);
            if n_old + i < rows {
                element = with_general_format(&element);
            }
            bytes.extend_from_slice(element.as_bytes());
        }
        if texts.is_empty() {
            return Ok(());
        }
        self.push(at..at, bytes, Addr::Structure { series });
        self.recount(series, shape, n_old + texts.len(), target)
    }

    fn truncate_points(
        &mut self,
        series: usize,
        target: EditTarget,
        keep: usize,
    ) -> Result<(), PatchError> {
        let s = self.series(series)?;
        let points = Self::points(s, target);
        if keep == 0 {
            return Err(PatchError::EmptyBlockRefused { series, target });
        }
        if keep >= points.len() {
            return Err(PatchError::PointOutOfRange {
                series,
                point: keep,
                len: points.len(),
            });
        }
        let shape =
            Self::shape(s, target).ok_or(PatchError::BlockNotResizable { series, target })?;
        let mut spans = points[keep..]
            .iter()
            .filter(|point| !point.is_missing())
            .map(|point| {
                point
                    .element_span
                    .clone()
                    .ok_or(PatchError::BlockNotResizable { series, target })
            });
        if let Some(first) = spans.next().transpose()? {
            let end = spans.try_fold(first.end, |_, span| span.map(|span| span.end))?;
            self.push(first.start..end, Vec::new(), Addr::Structure { series });
        }
        self.recount(series, shape, keep, target)
    }

    fn truncate_series(&mut self, keep: usize) -> Result<(), PatchError> {
        if keep == 0 {
            return Err(PatchError::EmptySeriesRefused);
        }
        let len = self.data.series.len();
        if keep >= len {
            return Err(PatchError::SeriesOutOfRange { series: keep, len });
        }
        if self.appended_series > 0
            || self.truncated_series
            || !self.inserted.is_empty()
            || !self.removed.is_empty()
        {
            return Err(PatchError::OverlappingStructureEdits { series: keep });
        }
        self.truncated_series = true;
        let first = self.data.series[keep].element_span.start;
        let last = self.data.series[len - 1].element_span.end;
        self.push(first..last, Vec::new(), Addr::Structure { series: keep });
        Ok(())
    }

    /// 마지막 계열을 템플릿으로 복제본 바이트를 만들어 그 뒤에 삽입한다.
    fn append_series(
        &mut self,
        name: Option<&str>,
        labels: Option<&[String]>,
        values: &[String],
    ) -> Result<(), PatchError> {
        let len = self.data.series.len();
        let new_index = len + self.appended_series;
        if self.truncated_series || !self.inserted.is_empty() || !self.removed.is_empty() {
            return Err(PatchError::OverlappingStructureEdits { series: new_index });
        }
        let clone = self.clone_series(new_index, name, labels, values, false)?;
        let at = self.data.series[len - 1].element_span.end;
        self.push(at..at, clone, Addr::Structure { series: new_index });
        self.appended_series += 1;
        Ok(())
    }

    /// [#6053] 복제본을 `at` 자리(최종 문서 기준)에 끼운다 — 앵커·재번호는 [`Planner::finish`].
    fn insert_series(
        &mut self,
        at: usize,
        name: Option<&str>,
        labels: Option<&[String]>,
        values: &[String],
    ) -> Result<(), PatchError> {
        if self.appended_series > 0 || self.truncated_series || !self.removed.is_empty() {
            return Err(PatchError::OverlappingStructureEdits { series: at });
        }
        let clone = self.clone_series(at, name, labels, values, true)?;
        self.inserted.push((at, clone));
        Ok(())
    }

    /// [#6053] `at` 계열(원본 기준)을 지운다 — 재번호는 [`Planner::finish`].
    fn remove_series(&mut self, at: usize) -> Result<(), PatchError> {
        if self.appended_series > 0 || self.truncated_series || !self.inserted.is_empty() {
            return Err(PatchError::OverlappingStructureEdits { series: at });
        }
        let len = self.data.series.len();
        if at >= len {
            return Err(PatchError::SeriesOutOfRange { series: at, len });
        }
        if self.removed.contains(&at) {
            return Err(PatchError::OverlappingStructureEdits { series: at });
        }
        self.removed.push(at);
        Ok(())
    }

    /// 마지막 계열을 템플릿으로 복제본 바이트를 만든다 — [`ChartEdit::AppendSeries`] 와
    /// [`ChartEdit::InsertSeries`] 가 같은 기계를 쓴다.
    ///
    /// 복제본은 템플릿 요소 바이트 조각을 **다시 스캔**해(구간이 조각 기준으로 나온다) 같은
    /// splice 로 고친다 — 재직렬화 없이 `c:f`·확장이 그대로 살아남는다. `number` 는 복제본의
    /// `c:idx`/`c:order` 값(= 최종 문서 기준 자리)이자 오류 보고 주소다. `strip_style` 이면
    /// 계열 최상위 `c:spPr` 와 `c:marker` 안 `c:symbol` 을 들어내 기본 스타일(Auto 마커·기본
    /// 선)로 되돌린다 — 한컴 편집기가 더한 계열에는 둘 다 없다(#6053 실측).
    fn clone_series(
        &self,
        number: usize,
        name: Option<&str>,
        labels: Option<&[String]>,
        values: &[String],
        strip_style: bool,
    ) -> Result<Vec<u8>, PatchError> {
        let len = self.data.series.len();
        let template_index = len - 1;
        let template = self.series(template_index)?;
        let new_index = number;
        let (Some(idx_span), Some(order_span)) = (&template.idx_span, &template.order_span) else {
            return Err(PatchError::SeriesNotClonable { series: new_index });
        };

        // 같은 목록의 점 증감을 반영한 행 수. 계열마다 길이가 다르면 그중 한 계열의 값이나 라벨 수와 같으면 된다.
        let rows = values.len();
        let mut known = false;
        for i in 0..len {
            known |= self.final_len(i, EditTarget::Value)? == rows
                || self.final_len(i, EditTarget::Label)? == rows;
        }
        if !known {
            return Err(PatchError::LengthMismatch {
                series: new_index,
                expected: self.final_len(template_index, EditTarget::Value)?,
                actual: rows,
            });
        }
        let has_labels = template.labels_shape.is_some() || !template.labels.is_empty();
        if let Some(labels) = labels {
            if labels.len() != rows {
                return Err(PatchError::LengthMismatch {
                    series: new_index,
                    expected: rows,
                    actual: labels.len(),
                });
            }
        }

        // 조각을 다시 스캔한다 — 구간은 조각 기준.
        let fragment = &self.xml[template.element_span.clone()];
        let fdata = scan_chart_values(fragment)
            .map_err(|_| PatchError::SeriesNotClonable { series: new_index })?;
        let fseries = fdata
            .series
            .first()
            .ok_or(PatchError::SeriesNotClonable { series: new_index })?;

        let mut fedits: Vec<ChartEdit> = Vec::new();
        // 값: 겹치는 점은 치환, 남는 쪽은 꼬리 증감.
        fill_block(&mut fedits, fseries, EditTarget::Value, values);
        // 라벨: 주면 값처럼, 안 주면 템플릿이 받는 라벨 편집을 물려받는다.
        if has_labels {
            match labels {
                Some(labels) => fill_block(&mut fedits, fseries, EditTarget::Label, labels),
                None => {
                    for edit in self.edits {
                        match edit {
                            ChartEdit::Value(v)
                                if v.series == template_index && v.target == EditTarget::Label =>
                            {
                                fedits.push(ChartEdit::Value(ValueEdit {
                                    series: 0,
                                    ..v.clone()
                                }));
                            }
                            ChartEdit::AppendPoints {
                                series,
                                target: EditTarget::Label,
                                texts,
                            } if *series == template_index => {
                                fedits.push(ChartEdit::AppendPoints {
                                    series: 0,
                                    target: EditTarget::Label,
                                    texts: texts.clone(),
                                });
                            }
                            ChartEdit::TruncatePoints {
                                series,
                                target: EditTarget::Label,
                                keep,
                            } if *series == template_index => {
                                fedits.push(ChartEdit::TruncatePoints {
                                    series: 0,
                                    target: EditTarget::Label,
                                    keep: *keep,
                                });
                            }
                            _ => {}
                        }
                    }
                }
            }
        }
        if let Some(name) = name {
            fedits.push(ChartEdit::SeriesName {
                series: 0,
                text: name.to_string(),
            });
        }

        let mut inner = Planner::new(fragment, &fdata, &fedits);
        for edit in &fedits {
            inner.add(edit).map_err(|e| e.with_series(new_index))?;
        }
        // 채번 — 조각 기준 구간은 fseries 의 것을 쓴다(템플릿 구간을 조각 오프셋으로 옮긴 것과 같다).
        let (Some(fidx), Some(forder)) = (&fseries.idx_span, &fseries.order_span) else {
            return Err(PatchError::SeriesNotClonable { series: new_index });
        };
        debug_assert_eq!(
            fidx.end - fidx.start,
            idx_span.end - idx_span.start,
            "템플릿과 조각의 idx 구간 길이가 다르다"
        );
        debug_assert_eq!(forder.end - forder.start, order_span.end - order_span.start);
        inner.push(
            fidx.clone(),
            new_index.to_string().into_bytes(),
            Addr::Structure { series: new_index },
        );
        inner.push(
            forder.clone(),
            new_index.to_string().into_bytes(),
            Addr::Structure { series: new_index },
        );
        // [#6053] 정체 경로 — 복제본의 스타일 구간을 들어내 기본으로 되돌린다. 꼬리 경로
        // (`AppendSeries`)는 템플릿 스타일을 그대로 물려받는다(바이트 불변 계약).
        if strip_style {
            if let Some(span) = fseries.sp_pr_span.clone() {
                inner.push(span, Vec::new(), Addr::Structure { series: new_index });
            }
            if let Some(span) = fseries.symbol_span.clone() {
                inner.push(span, Vec::new(), Addr::Structure { series: new_index });
            }
        }
        splice(fragment, inner.splices).map_err(|e| e.with_series(new_index))
    }

    /// [#6053] 정체 경로의 앵커·재번호 일괄 계산 — 편집을 전부 받은 뒤 한 번 돈다.
    fn finish(&mut self) -> Result<(), PatchError> {
        if !self.inserted.is_empty() && !self.removed.is_empty() {
            // add() 가 먼저 거르지만, 방어로 한 번 더.
            return Err(PatchError::OverlappingStructureEdits {
                series: self.inserted[0].0,
            });
        }
        if !self.inserted.is_empty() {
            self.finish_inserts()?;
        }
        if !self.removed.is_empty() {
            self.finish_removes()?;
        }
        Ok(())
    }

    /// 자리가 밀린 원본 계열의 `c:idx`/`c:order` 를 새 자리로 치환한다.
    ///
    /// `dPt` 안의 `c:idx` 는 스캐너가 서브트리째 건너뛰므로 여기 못 온다
    /// (`dpt_idx_does_not_override_series_idx` 가 고정).
    fn renumber(&mut self, series: usize, number: usize) -> Result<(), PatchError> {
        let s = self.series(series)?;
        let (Some(idx), Some(order)) = (s.idx_span.clone(), s.order_span.clone()) else {
            return Err(PatchError::SeriesNotRenumberable { series });
        };
        self.push(
            idx,
            number.to_string().into_bytes(),
            Addr::Structure { series },
        );
        self.push(
            order,
            number.to_string().into_bytes(),
            Addr::Structure { series },
        );
        Ok(())
    }

    /// 삽입 자리를 뺀 빈 칸에 원본 계열이 순서대로 들어간다고 보고, 각 삽입은 "바로 뒤에 올
    /// 원본"의 요소 시작을 앵커로 쓴다(뒤에 원본이 없으면 마지막 원본의 요소 끝).
    fn finish_inserts(&mut self) -> Result<(), PatchError> {
        let mut inserted = std::mem::take(&mut self.inserted);
        inserted.sort_by_key(|(at, _)| *at);
        let n = self.data.series.len();
        let n_final = n + inserted.len();
        for pair in inserted.windows(2) {
            if pair[0].0 == pair[1].0 {
                return Err(PatchError::OverlappingStructureEdits { series: pair[0].0 });
            }
        }
        if let Some((at, _)) = inserted.last() {
            if *at >= n_final {
                return Err(PatchError::SeriesOutOfRange {
                    series: *at,
                    len: n_final,
                });
            }
        }
        let insert_pos: Vec<usize> = inserted.iter().map(|(at, _)| *at).collect();
        // 원본 i 의 최종 자리 — 삽입 자리를 뺀 빈 칸을 순서대로 차지한다.
        let orig_final: Vec<usize> = (0..n_final)
            .filter(|slot| insert_pos.binary_search(slot).is_err())
            .collect();
        for (at, bytes) in inserted {
            // 최종 자리가 `at` 보다 큰 첫 원본 앞에 놓는다.
            let anchor = match orig_final.partition_point(|&f| f < at) {
                a if a < n => self.data.series[a].element_span.start,
                _ => self.data.series[n - 1].element_span.end,
            };
            self.push(anchor..anchor, bytes, Addr::Structure { series: at });
        }
        for (i, &slot) in orig_final.iter().enumerate() {
            if slot != i {
                self.renumber(i, slot)?;
            }
        }
        Ok(())
    }

    fn finish_removes(&mut self) -> Result<(), PatchError> {
        let mut removed = std::mem::take(&mut self.removed);
        removed.sort_unstable();
        let n = self.data.series.len();
        if removed.len() >= n {
            return Err(PatchError::EmptySeriesRefused);
        }
        for &at in &removed {
            let span = self.data.series[at].element_span.clone();
            self.push(span, Vec::new(), Addr::Structure { series: at });
        }
        for i in 0..n {
            if removed.binary_search(&i).is_ok() {
                continue;
            }
            let shift = removed.partition_point(|&r| r < i);
            if shift > 0 {
                self.renumber(i, i - shift)?;
            }
        }
        Ok(())
    }
}

/// 블록 하나를 `texts` 로 채우는 편집 — 겹치는 점은 치환, 모자라면 꼬리 추가, 남으면 꼬리 삭제.
fn fill_block(
    edits: &mut Vec<ChartEdit>,
    series: &ChartSeries,
    target: EditTarget,
    texts: &[String],
) {
    let points = match target {
        EditTarget::Value => &series.values,
        EditTarget::Label => &series.labels,
    };
    let overlap = points.len().min(texts.len());
    for (i, text) in texts.iter().enumerate().take(overlap) {
        edits.push(ChartEdit::Value(ValueEdit {
            series: 0,
            point: i,
            target,
            text: text.clone(),
        }));
    }
    if texts.len() > points.len() {
        edits.push(ChartEdit::AppendPoints {
            series: 0,
            target,
            texts: texts[points.len()..].to_vec(),
        });
    } else if texts.len() < points.len() {
        edits.push(ChartEdit::TruncatePoints {
            series: 0,
            target,
            keep: texts.len(),
        });
    }
}

/// 새 점 요소 — 코퍼스(한컴) 형상 그대로 `<c:pt idx="n"><c:v>text</c:v></c:pt>`.
fn point_element(prefix: &str, idx: usize, text: &str) -> String {
    let text = escaped(text);
    format!("<{prefix}pt idx=\"{idx}\"><{prefix}v>{text}</{prefix}v></{prefix}pt>")
}

/// 여는 태그를 닫는 `>`의 자리. 속성값 안의 `>`(표시 형식 `[>1]0.0`)는 태그를 닫지 않는다.
fn open_tag_end(element: &str) -> Option<usize> {
    let mut quote = None;
    element.bytes().position(|byte| match quote {
        Some(open) => {
            if byte == open {
                quote = None;
            }
            false
        }
        None => {
            if matches!(byte, b'"' | b'\'') {
                quote = Some(byte);
            }
            byte == b'>'
        }
    })
}

fn with_general_format(element: &str) -> String {
    element.replacen("><", " formatCode=\"General\"><", 1)
}

/// [#5652] 편집 목록(값 치환 + 구조 편집)을 적용한 XML 을 만든다.
///
/// `data` 는 **같은 `xml`** 에서 나온 스캔이어야 한다 — 구간이 그 바이트 기준이다.
/// 하나라도 거부되면 `Err` 이고 아무것도 쓰지 않는다.
pub fn apply_chart_edits(
    xml: &[u8],
    data: &ChartData,
    edits: &[ChartEdit],
) -> Result<Vec<u8>, PatchError> {
    let mut planner = Planner::new(xml, data, edits);
    for edit in edits {
        planner.add(edit)?;
    }
    planner.finish()?;
    splice(xml, planner.splices)
}

/// 데이터 표의 열 이름(0 → `A`, 26 → `AA`).
fn column_name(mut index: usize) -> String {
    let mut name = Vec::new();
    loop {
        name.push(b'A' + (index % 26) as u8);
        if index < 26 {
            break;
        }
        index = index / 26 - 1;
    }
    name.reverse();
    String::from_utf8(name).unwrap_or_default()
}

/// 카테고리 블록 `<c:cat>…</c:cat>` 하나를 합성한다. `levels` 는 바깥 층(데이터 표 왼쪽 열부터)이다.
///
/// 한 층이면 한컴 저장본과 같은 `strRef/strCache`, 여러 층이면 `multiLvlStrRef/multiLvlStrCache`
/// 이다. 다층 캐시는 첫 `c:lvl` 이 축에 붙은 안쪽 층이고 바깥으로 갈수록 뒤에 온다. 바깥 층은
/// 빈 칸이 묶음이 이어진다는 뜻이라 글이 있는 칸만 `c:pt` 로 쓴다.
fn category_block(prefix: &str, labels: &[String], levels: &[Vec<String>]) -> String {
    let p = prefix;
    let rows = labels.len();
    // ponytail: 계열 값·이름의 `c:f` 열은 옮기지 않는다(행 증감도 `c:f` 를 고치지 않는 기존 규칙과 같다).
    let formula = format!("Sheet1!$A$2:${}${}", column_name(levels.len()), rows + 1);
    let points = |texts: &[String], sparse: bool| {
        texts
            .iter()
            .enumerate()
            .filter(|(_, text)| !(sparse && text.is_empty()))
            .map(|(i, text)| point_element(p, i, text))
            .collect::<String>()
    };
    if levels.is_empty() {
        return format!(
            "<{p}cat><{p}strRef><{p}f>{formula}</{p}f><{p}strCache><{p}ptCount val=\"{rows}\"/>{}</{p}strCache></{p}strRef></{p}cat>",
            points(labels, false)
        );
    }
    let mut lvls = format!("<{p}lvl>{}</{p}lvl>", points(labels, false));
    for level in levels.iter().rev() {
        lvls.push_str(&format!("<{p}lvl>{}</{p}lvl>", points(level, true)));
    }
    format!(
        "<{p}cat><{p}multiLvlStrRef><{p}f>{formula}</{p}f><{p}multiLvlStrCache><{p}ptCount val=\"{rows}\"/>{lvls}</{p}multiLvlStrCache></{p}multiLvlStrRef></{p}cat>"
    )
}

/// 카테고리 계열의 라벨 블록(`c:cat`)을 통째로 다시 쓴다 — 다층 라벨을 넣고 빼는 길이다.
///
/// `target` 이 `None` 이면 계열마다 안쪽 층만 남겨 한 층으로 접는다(다층 차트의 행·계열 편집을
/// 한 층 경로로 돌리기 위한 앞 단계). `Some((labels, levels))` 면 라벨 블록을 가진 모든 카테고리
/// 계열에 그 라벨을 쓴다. `levels` 는 바깥 층(데이터 표 왼쪽 열부터)이고 각 층의 길이는
/// `labels` 와 같아야 한다. 비면 한 층이다. 텍스트 검사는 호출자 몫이다.
pub fn set_category_levels(
    xml: &[u8],
    data: &ChartData,
    target: Option<(&[String], &[Vec<String>])>,
) -> Result<Vec<u8>, PatchError> {
    let mut planned = Vec::new();
    for (series, s) in data.series.iter().enumerate() {
        let Some(shape) = s.labels_shape.as_ref() else {
            continue;
        };
        if s.axis != super::data::SeriesAxis::Category {
            continue;
        }
        let bytes = match target {
            Some((labels, levels)) => {
                if let Some(level) = levels.iter().find(|level| level.len() != labels.len()) {
                    return Err(PatchError::LengthMismatch {
                        series,
                        expected: labels.len(),
                        actual: level.len(),
                    });
                }
                category_block(&s.prefix, labels, levels)
            }
            None => {
                let labels: Vec<String> = s.labels.iter().map(|p| p.text.clone()).collect();
                category_block(&s.prefix, &labels, &[])
            }
        };
        planned.push(Splice {
            span: shape.element_span.clone(),
            bytes: bytes.into_bytes(),
            seq: planned.len(),
            addr: Addr::Structure { series },
        });
    }
    splice(xml, planned)
}

/// 거품형 계열의 크기 블록(`c:bubbleSize`)을 다시 쓴다.
///
/// `sizes[i]` 가 `None` 이거나 지금 값과 같은 계열은 건드리지 않는다. 값은 계열의 점 개수와 같은
/// 개수의 수치이고 검사는 호출자 몫이다.
pub fn set_bubble_sizes(
    xml: &[u8],
    data: &ChartData,
    sizes: &[Option<Vec<String>>],
) -> Result<Vec<u8>, PatchError> {
    let mut planned = Vec::new();
    for (series, (s, want)) in data.series.iter().zip(sizes).enumerate() {
        let (Some(want), Some(values)) = (want, s.values_shape.as_ref()) else {
            continue;
        };
        if want.len() != s.values.len() {
            return Err(PatchError::LengthMismatch {
                series,
                expected: s.values.len(),
                actual: want.len(),
            });
        }
        if s.sizes.len() == want.len() && s.size_texts() == *want {
            continue;
        }
        let p = &s.prefix;
        let points: String = want
            .iter()
            .enumerate()
            .map(|(idx, text)| format!("<{p}pt idx=\"{idx}\"><{p}v>{text}</{p}v></{p}pt>"))
            .collect();
        // 블록이 없던 계열은 `c:yVal` 바로 뒤에 넣는다(스키마 순서).
        let end = values.element_span.end;
        planned.push(Splice {
            span: s.sizes_span.clone().unwrap_or(end..end),
            bytes: format!(
                "<{p}bubbleSize><{p}numLit><{p}formatCode>General</{p}formatCode><{p}ptCount val=\"{}\"/>{points}</{p}numLit></{p}bubbleSize>",
                want.len()
            )
            .into_bytes(),
            seq: planned.len(),
            addr: Addr::Structure { series },
        });
    }
    splice(xml, planned)
}

/// 값 구간을 새 텍스트로 갈아끼운 XML 을 만든다.
///
/// `data` 는 **같은 `xml`** 에서 나온 스캔이어야 한다 — 구간이 그 바이트 기준이다.
/// 모든 편집이 자기 원래 텍스트를 되쓰면 결과는 입력과 바이트 동일하다.
///
/// [#5652] [`apply_chart_edits`] 의 값 전용 얇은 래퍼다 — B1 호출부는 그대로 돈다.
pub fn apply_value_edits(
    xml: &[u8],
    data: &ChartData,
    edits: &[ValueEdit],
) -> Result<Vec<u8>, PatchError> {
    let edits: Vec<ChartEdit> = edits.iter().cloned().map(ChartEdit::Value).collect();
    apply_chart_edits(xml, data, &edits)
}

#[cfg(test)]
mod tests {
    use super::super::data::scan_chart_values;
    use super::*;

    const CHART: &str = concat!(
        r#"<c:chartSpace><c:chart><c:plotArea><c:barChart><c:ser>"#,
        r#"<c:val><c:numRef><c:f>Sheet1!$B$2:$B$3</c:f><c:numCache><c:ptCount val="2"/>"#,
        r#"<c:pt idx="0"><c:v>4.3</c:v></c:pt><c:pt idx="1"><c:v>2.5</c:v></c:pt>"#,
        r#"</c:numCache></c:numRef></c:val>"#,
        r#"</c:ser></c:barChart></c:plotArea>"#,
        r#"<c:extLst><ho:hncChartStyle val="1"/></c:extLst></c:chart></c:chartSpace>"#,
    );

    fn edit(series: usize, point: usize, text: &str) -> ValueEdit {
        ValueEdit {
            series,
            point,
            target: EditTarget::Value,
            text: text.to_string(),
        }
    }

    #[test]
    fn identity_edit_is_byte_identical() {
        let xml = CHART.as_bytes();
        let data = scan_chart_values(xml).expect("스캔");
        let edits: Vec<ValueEdit> = data.series[0]
            .values
            .iter()
            .enumerate()
            .map(|(i, p)| edit(0, i, &p.text))
            .collect();
        assert_eq!(apply_value_edits(xml, &data, &edits).expect("패치"), xml);
    }

    #[test]
    fn unknown_elements_survive_the_edit() {
        let xml = CHART.as_bytes();
        let data = scan_chart_values(xml).expect("스캔");
        let out = apply_value_edits(xml, &data, &[edit(0, 0, "91.7")]).expect("패치");
        let text = String::from_utf8(out).expect("UTF-8");
        assert!(text.contains("<c:v>91.7</c:v>"));
        assert!(text.contains("<c:v>2.5</c:v>"), "다른 값이 바뀌었다");
        assert!(text.contains("ho:hncChartStyle"), "모델 밖 요소가 사라졌다");
        assert!(text.contains("Sheet1!$B$2:$B$3"), "c:f 가 사라졌다");
    }

    /// 점의 표시 형식에 든 `>`를 태그의 끝으로 읽지 않는다.
    #[test]
    fn clearing_a_value_keeps_a_greater_than_sign_in_its_format() {
        for open in [
            r#"<c:pt idx="0" formatCode="[>1]0.0;0">"#,
            r#"<c:pt idx="0" formatCode='[>1]"개";0'>"#,
        ] {
            let xml = CHART.replacen(r#"<c:pt idx="0">"#, open, 1);
            let data = scan_chart_values(xml.as_bytes()).expect("스캔");
            let out = apply_value_edits(xml.as_bytes(), &data, &[edit(0, 0, "")]).expect("패치");
            let want = xml.replacen("<c:v>4.3</c:v>", "<c:v/>", 1);
            assert_eq!(String::from_utf8(out).expect("UTF-8"), want);
        }
    }

    #[test]
    fn multiple_edits_apply_in_any_order() {
        let xml = CHART.as_bytes();
        let data = scan_chart_values(xml).expect("스캔");
        let forward = apply_value_edits(xml, &data, &[edit(0, 0, "1"), edit(0, 1, "2")]);
        let reverse = apply_value_edits(xml, &data, &[edit(0, 1, "2"), edit(0, 0, "1")]);
        assert_eq!(forward.expect("정방향"), reverse.expect("역방향"));
    }

    #[test]
    fn no_edits_returns_the_input() {
        let xml = CHART.as_bytes();
        let data = scan_chart_values(xml).expect("스캔");
        assert_eq!(apply_value_edits(xml, &data, &[]).expect("패치"), xml);
    }

    #[test]
    fn shorter_and_longer_replacements_shift_only_the_tail() {
        let xml = CHART.as_bytes();
        let data = scan_chart_values(xml).expect("스캔");
        let out = apply_value_edits(xml, &data, &[edit(0, 0, "1234567")]).expect("패치");
        assert_eq!(out.len(), xml.len() + 4);
        let out = apply_value_edits(xml, &data, &[edit(0, 0, "1")]).expect("패치");
        assert_eq!(out.len(), xml.len() - 2);
    }

    #[test]
    fn control_characters_are_refused_and_xml_characters_are_escaped() {
        let xml = CHART.as_bytes();
        let data = scan_chart_values(xml).expect("스캔");
        assert!(apply_value_edits(xml, &data, &[edit(0, 0, "a\nb")]).is_err());
        // XML 문자는 이스케이프해 쓰고, 다시 읽으면 같은 글이다. 그대로 되쓰면 바이트도 같다.
        let text = "1 < 2 & R&D > &amp;";
        let out = apply_value_edits(xml, &data, &[edit(0, 0, text)]).expect("패치");
        let data = scan_chart_values(&out).expect("스캔");
        assert_eq!(data.series[0].values[0].text, text);
        assert_eq!(
            apply_value_edits(&out, &data, &[edit(0, 0, text)]).expect("패치"),
            out
        );
    }

    /// 파일의 항목 이름에 줄바꿈이 있어도 그대로 두면 계열을 넣거나 덧붙일 수 있다. 새로 쓴 제어 문자는
    /// 여전히 거절한다.
    #[test]
    fn unchanged_labels_with_line_breaks_are_copied() {
        let xml = concat!(
            r#"<c:chartSpace><c:chart><c:plotArea><c:barChart><c:ser>"#,
            r#"<c:idx val="0"/><c:order val="0"/>"#,
            r#"<c:cat><c:strLit><c:ptCount val="1"/>"#,
            "<c:pt idx=\"0\"><c:v>위\n아래</c:v></c:pt></c:strLit></c:cat>",
            r#"<c:val><c:numLit><c:ptCount val="1"/>"#,
            r#"<c:pt idx="0"><c:v>1</c:v></c:pt></c:numLit></c:val>"#,
            r#"</c:ser></c:barChart></c:plotArea></c:chart></c:chartSpace>"#,
        );
        let data = scan_chart_values(xml.as_bytes()).expect("스캔");
        let labels = |text: &str| Some(vec![text.to_string()]);
        let values = vec!["2".to_string()];
        let insert = |label: &str| ChartEdit::InsertSeries {
            at: 0,
            name: None,
            labels: labels(label),
            values: values.clone(),
        };
        let append = |label: &str| ChartEdit::AppendSeries {
            name: None,
            labels: labels(label),
            values: values.clone(),
        };
        for edit in [insert("위\n아래"), append("위\n아래")] {
            let out = apply_chart_edits(xml.as_bytes(), &data, &[edit]).expect("계열 추가");
            let text = String::from_utf8(out).unwrap();
            assert_eq!(text.matches("<c:v>위\n아래</c:v>").count(), 2, "{text}");
        }
        for edit in [insert("위\n새 줄"), append("위\n새 줄")] {
            assert!(matches!(
                apply_chart_edits(xml.as_bytes(), &data, &[edit]),
                Err(PatchError::UnsafeText { .. })
            ));
        }
    }

    #[test]
    fn bad_addresses_are_refused() {
        let xml = CHART.as_bytes();
        let data = scan_chart_values(xml).expect("스캔");
        assert_eq!(
            apply_value_edits(xml, &data, &[edit(9, 0, "1")]),
            Err(PatchError::SeriesOutOfRange { series: 9, len: 1 })
        );
        assert_eq!(
            apply_value_edits(xml, &data, &[edit(0, 9, "1")]),
            Err(PatchError::PointOutOfRange {
                series: 0,
                point: 9,
                len: 2
            })
        );
    }

    #[test]
    fn duplicate_target_is_refused() {
        let xml = CHART.as_bytes();
        let data = scan_chart_values(xml).expect("스캔");
        assert_eq!(
            apply_value_edits(xml, &data, &[edit(0, 0, "1"), edit(0, 0, "2")]),
            Err(PatchError::DuplicateTarget {
                series: 0,
                point: 0
            })
        );
    }

    /// 결측치 `<c:v/>` 는 요소째 채우고 점의 속성은 둔다. 이웃만 고치면 빈 채로 남는다.
    #[test]
    fn blank_value_is_filled_and_its_neighbours_leave_it_alone() {
        let xml = concat!(
            r#"<c:chartSpace><c:chart><c:plotArea><c:barChart><c:ser>"#,
            r#"<c:val><c:numLit><c:ptCount val="2"/>"#,
            r#"<c:pt idx="0" formatCode="General"><c:v/></c:pt><c:pt idx="1"><c:v>2</c:v></c:pt>"#,
            r#"</c:numLit></c:val></c:ser></c:barChart></c:plotArea></c:chart></c:chartSpace>"#,
        );
        let data = scan_chart_values(xml.as_bytes()).expect("스캔");
        let patched = |point: usize| {
            let out = apply_value_edits(xml.as_bytes(), &data, &[edit(0, point, "5")]);
            String::from_utf8(out.expect("패치")).expect("UTF-8")
        };
        assert_eq!(patched(0), xml.replace("<c:v/>", "<c:v>5</c:v>"));
        assert_eq!(patched(1), xml.replace("<c:v>2</c:v>", "<c:v>5</c:v>"));
    }

    /// [#5652] 카테고리 라벨도 캐시 텍스트 치환 대상이다 — B1 의 `LabelNotEditable` 거부는
    /// 사라졌고, 허용 여부(의도 플래그)는 코어가 정한다. `c:f` 는 그대로다.
    #[test]
    fn category_label_edit_replaces_the_cache_text() {
        let xml = concat!(
            r#"<c:chartSpace><c:chart><c:plotArea><c:barChart><c:ser>"#,
            r#"<c:cat><c:strRef><c:f>Sheet1!$A$2</c:f><c:strCache><c:ptCount val="1"/>"#,
            r#"<c:pt idx="0"><c:v>항목</c:v></c:pt></c:strCache></c:strRef></c:cat>"#,
            r#"<c:val><c:numLit><c:pt idx="0"><c:v>1</c:v></c:pt></c:numLit></c:val>"#,
            r#"</c:ser></c:barChart></c:plotArea></c:chart></c:chartSpace>"#,
        );
        let data = scan_chart_values(xml.as_bytes()).expect("스캔");
        let out = apply_value_edits(
            xml.as_bytes(),
            &data,
            &[ValueEdit {
                series: 0,
                point: 0,
                target: EditTarget::Label,
                text: "새 항목".to_string(),
            }],
        )
        .expect("라벨 치환");
        let text = String::from_utf8(out).expect("UTF-8");
        assert!(text.contains("<c:v>새 항목</c:v>"), "{text}");
        assert!(text.contains("Sheet1!$A$2"), "c:f 가 사라졌다");
        assert!(text.contains("<c:v>1</c:v>"), "값이 바뀌었다");
    }
}
