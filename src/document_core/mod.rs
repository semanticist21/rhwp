//! 문서 핵심 도메인 모델
//!
//! HWP 문서의 도메인 상태와 로직을 캡슐화한다.
//! WASM/PyO3/MCP 등 어떤 어댑터에서도 독립적으로 사용할 수 있다.

mod viewport_layout;
pub(crate) use viewport_layout::ViewportLayout;
pub use viewport_layout::ViewportLayoutProgress;
pub(crate) mod helpers;
pub(crate) use helpers::*;

/// 문단 서식 JSON(`--props` 등)이 바꿀 속성을 하나라도 담는지 (#8439). 어댑터가 아무 키도
/// 읽지 못한 입력을 성공으로 처리하지 않도록 미리 확인할 때 쓴다.
pub fn para_format_props_have_effect(props_json: &str) -> bool {
    helpers::para_format_props_have_effect(props_json)
}

/// 글자 서식 JSON 이 바꿀 속성을 하나라도 담는지 (#8439).
pub fn char_format_props_have_effect(props_json: &str) -> bool {
    helpers::char_format_props_have_effect(props_json)
}

#[cfg(feature = "pdf-import")]
mod pdf_import_session;
#[cfg(feature = "pdf-import")]
pub use pdf_import_session::PdfImportSession;

pub mod builders;
mod canvas_metric_requests;
mod canvas_metrics;
mod page_cache;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) mod range_history;
use page_cache::{OutputCache, PageCache};

// 문서별 보유 입력 상한. 레이어 트리에는 Native 스냅샷 한 건까지 담을 수 있다.
const PAGE_TREE_BUDGET: usize = 64 << 20;
const LAYER_JSON_BUDGET: usize = 64 << 20;
const LAYER_TREE_BUDGET: usize = crate::paint::input_cost::MAX_SNAPSHOT_PAYLOAD_BYTES;

mod native_pua_fonts;
pub use native_pua_fonts::NativePuaFontRequest;
mod font_environment;
mod host_font_environment;
mod print_job;
pub use print_job::PrintJobContext;
mod loaded_frame_restore;
mod table_reflow_owners;
mod tac_host_rows;
pub use canvas_metric_requests::{CanvasMetricBatch, CanvasMetricReply, CanvasMetricRequest};
pub use host_font_environment::{
    DeclaredFontFallbackRequest, ObservedFontFallback, ObservedFontSource,
};
mod commands;
pub(crate) use commands::bin_data_prune::{
    visit_bin_data_refs, visit_pictures, visit_seen_bin_data_refs, RawRecord,
};
pub use commands::paragraph_block::{
    FillTemplateRequest, FillTemplateResult, ImportParagraphBlockLimits,
    ImportParagraphBlockPreview, ImportParagraphBlockRequest, ImportParagraphBlockResult,
    ImportResourceCounts, ParagraphBlockBudget, ParagraphBlockCopy, ParagraphBlockLimits,
    ParagraphBlockMapping, ParagraphBlockPathStep, ParagraphBlockValidationError,
    RepeatParagraphBlockRequest, RepeatParagraphBlockResult, RepeatTableRowsRequest,
    RepeatTableRowsResult, TemplateBinding, TemplateFillPreview, TemplateFillRequest,
    TemplateFillTarget, TemplateOperation, TemplateOperationResult, TemplateScope,
    TEMPLATE_REQUEST_MAX_BYTES,
};
pub(crate) use commands::private_info::{
    document_has_private_info, private_info_command_from_parameters, private_info_hwpx_parameters,
};
pub(crate) use commands::table_formula::{follow_removed_rows, formulas_referring_back};
pub use commands::{
    check_picture_props, check_shape_props, ComposeHost, ControlCode, PrivateInfoRange,
    TableColumnWidths, TableCreationOptions,
};
pub(crate) use converters::hwpx_to_hwp::{for_each_ole_mut, used_border_fills};
pub mod converters;
pub(crate) mod html_table_import;
mod html_table_width;
/// 한글 클립보드 문서모델(hwpjson) → HWPX 변환
pub mod hwpjson;
pub mod hyperlink;
pub(crate) mod hyperlink_spans;
pub mod inline_control;
pub mod native_interaction;
pub mod queries;
pub mod table_calc;
pub mod text_security;
pub mod validation;

use crate::model::control::Control;
use crate::model::document::Document;
use crate::model::event::DocumentEvent;
use crate::model::header_footer::HeaderFooterApply;
use crate::model::paragraph::Paragraph;
use crate::model::table::TableTransposeData;
use crate::paint::PageLayerTree;
use crate::renderer::composer::ComposedParagraph;
use crate::renderer::height_measurer::{MeasuredSection, MeasuredTable};
use crate::renderer::layout::LayoutEngine;
use crate::renderer::pagination::PaginationResult;
use crate::renderer::render_normalization::{RenderNormalizationOverlay, RenderPath};
use crate::renderer::render_tree::PageRenderTree;
use crate::renderer::style_resolver::ResolvedStyleSet;
use crate::renderer::typeset::ResumableTablePaginationJob;
use crate::renderer::DEFAULT_DPI;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::Arc;

/// 비우기 전까지 남기는 내부 불일치 줄 수.
const MAX_DIAGNOSTICS: usize = 50;

/// 기본 폰트 fallback 경로
pub const DEFAULT_FALLBACK_FONT: &str = "/usr/share/fonts/truetype/nanum/NanumGothic.ttf";
pub(crate) const TABLE_CAPTION_CELL_SENTINEL: usize = 65_534;

/// Studio/WASM의 `applyTo` 숫자를 core 열거형으로 변환한다.
///
/// 공개 API의 기존 호환 규칙대로 1=짝수, 2=홀수, 나머지는 양쪽이다.
pub(crate) fn header_footer_apply_from_u8(value: u8) -> HeaderFooterApply {
    match value {
        1 => HeaderFooterApply::Even,
        2 => HeaderFooterApply::Odd,
        _ => HeaderFooterApply::Both,
    }
}

/// 머리말·꼬리말 편집 API의 `applyTo`가 이 값 이상이면 구역의 `applyTo - 16`번째 바탕쪽을 가리킨다.
///
/// 바탕쪽 문단도 머리말처럼 쪽 하나에 그리는 독립 문단 목록이라, 글 입력·지우기·문단 나누기·
/// 서식·캐럿·선택 질의를 같은 API로 편집한다.
pub const MASTER_PAGE_APPLY_BASE: u8 = 16;

/// 셀 경로 API의 부모 문단 번호가 이 값이면 경로 뿌리는 본문 문단이 아니라 구역의 바탕쪽이다.
///
/// 바탕쪽은 본문 문단의 컨트롤이 아니라 구역 정의에 있다. 이 뿌리의 첫 마디는 머리말 마디와 같은 꼴
/// `(바탕쪽 번호, 0, 바탕쪽 문단)`이고, 그 뒤는 본문 셀 경로처럼 표·글상자를 따라간다. 그래서 바탕쪽
/// 안 표 칸도 `...ByPath` API로 글 입력·서식·개체·캐럿·선택을 다룬다.
pub const MASTER_PAGE_ROOT_PARA: usize = 0x7FFF_0000;

/// `applyTo`가 바탕쪽을 가리키면 그 바탕쪽 번호.
pub(crate) fn master_page_slot(apply_to: u8) -> Option<usize> {
    apply_to
        .checked_sub(MASTER_PAGE_APPLY_BASE)
        .map(usize::from)
}

/// core 열거형을 Studio/WASM의 `applyTo` 숫자로 변환한다.
pub(crate) fn header_footer_apply_to_u8(value: HeaderFooterApply) -> u8 {
    match value {
        HeaderFooterApply::Both => 0,
        HeaderFooterApply::Even => 1,
        HeaderFooterApply::Odd => 2,
    }
}

/// 내부 클립보드 데이터
pub(crate) struct ClipboardData {
    /// 복사된 문단들 (서식 정보 포함)
    pub(crate) paragraphs: Vec<Paragraph>,
    /// 플레인 텍스트
    pub(crate) plain_text: String,
    /// The copied control owns renderer text-reflow provenance that must be
    /// inherited by a pasted table clone.
    pub(crate) copied_table_text_reflowed: bool,
    /// 다른 문서에서 들여온 조각인가.
    pub(crate) from_other_document: bool,
    /// 표로 바꾸거나 다른 칸으로 옮길 조각인가. 원래 글은 곧 지우므로 변경 기록도 함께 옮긴다.
    pub(crate) moves_history: bool,
    /// 되돌리기가 이 문서에서 없앤 모양·그림을 조각이 쓰면, 번호가 가리키는 자원을 지닌 되돌리기 전 문서.
    pub(crate) resources: Option<std::sync::Arc<Document>>,
}

/// 표 셀 행/열 바꿈 전용 내부 버퍼
pub(crate) struct TableTransposeClipboard {
    pub(crate) data: TableTransposeData,
    /// [`ClipboardData::resources`]와 같다.
    pub(crate) resources: Option<std::sync::Arc<Document>>,
}

/// 잠깐 비켜 둔 내부 클립보드(조각·떠 있는 개체 붙이기 횟수).
/// 편집이 클립보드를 작업 자리로 빌릴 때 사용자의 마지막 복사를 지킨다. 행/열 바꿈 버퍼는
/// 그 복사·붙이기 명령만 쓰므로 비켜 두지 않는다.
pub(crate) struct SavedClipboard {
    pub(crate) clipboard: Option<ClipboardData>,
    pub(crate) paste_cascade_count: u32,
}

/// [#2424] deferred cell edit가 이후 pagination job에 넘기는 최소 target descriptor.
///
/// resumable engine이 붙기 전까지 실제 flush는 기존 동기 `paginate()`를 사용하며,
/// 성공한 pagination은 이 descriptor를 소비한다.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DeferredPaginationDescriptor {
    pub(crate) revision: u64,
    pub(crate) section_index: usize,
    pub(crate) para_index: usize,
    pub(crate) control_index: usize,
    pub(crate) cell_index: usize,
    pub(crate) cell_para_index: usize,
    pub(crate) cell_flow_changed: bool,
    /// 기존 pagination에서 target table의 첫 fragment가 있던 global page.
    /// 실제 최초 changed fragment는 synchronous oracle 비교 뒤 더 좁힌다.
    pub(crate) target_first_page: Option<u32>,
    pub(crate) table_structure_fingerprint: u64,
}

/// [#2424] pending pagination job이 descriptor 좌표를 다시 조회한 결과.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DeferredPaginationTargetStatus {
    Current,
    Superseded,
    TargetMissing,
    StructureChanged,
}

pub(crate) struct PendingPaginationJob {
    pub(crate) descriptor: DeferredPaginationDescriptor,
    pub(crate) renderer_job: ResumableTablePaginationJob,
    pub(crate) measured: MeasuredSection,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeferredPaginationJobState {
    None,
    Pending,
    Complete,
    Fallback,
    Stale,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeferredPaginationStepResult {
    pub state: DeferredPaginationJobState,
    pub revision: u64,
    pub fragments_processed: usize,
    pub page_count: u32,
}

#[derive(Clone, Copy)]
pub(crate) enum NormalizedComposition {
    Source,
    Recompose,
    FloatingStack,
}

pub(crate) struct RenderNormalizedSection {
    pub(crate) source_revision: u64,
    pub(crate) paragraphs: Arc<Vec<Paragraph>>,
    pub(crate) composed: Arc<Vec<ComposedParagraph>>,
    /// 세로쓰기 구역에서 대역 그림으로 짠 글자처럼 둔 표·그림의 원래 개체.
    pub(crate) vertical_objects:
        Arc<Vec<crate::renderer::render_normalization::vertical_objects::VerticalObject>>,
    viewport_composition: Vec<NormalizedComposition>,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) struct TableTextReflowKey(usize);

impl TableTextReflowKey {
    pub(crate) fn from_table(table: &crate::model::table::Table) -> Self {
        Self(table as *const crate::model::table::Table as usize)
    }
}

#[derive(Default)]
pub(crate) struct RenderNormalizationState {
    pub(crate) document_epoch: u64,
    pub(crate) section_revisions: Vec<u64>,
    pub(crate) sections: Vec<Option<RenderNormalizedSection>>,
    pub(crate) path_revisions: HashMap<RenderPath, u64>,
    /// Stable live Box identities whose stored frame was superseded by text
    /// reflow. Box pointees survive paragraph/control-vector moves; clones are
    /// admitted only by explicit split/clipboard inheritance.
    pub(crate) text_reflowed_tables: table_reflow_owners::TableReflowOwners,
    pub(crate) loaded_frames: Option<loaded_frame_restore::LoadedFrames>,
    pub(crate) overlay: Arc<RenderNormalizationOverlay>,
}

type BinDataRetention =
    Arc<std::collections::BTreeSet<commands::bin_data_prune::BinDataRetentionKey>>;

#[derive(Clone)]
struct DocumentSnapshot {
    id: u32,
    document: Document,
    text_reflowed_tables: table_reflow_owners::TableReflowSnapshot,
    loaded_unreferenced_bin_data: BinDataRetention,
    removed_changes: Vec<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PrintSolidFillPrefix {
    NoFillBefore(u32),
    FirstFillOn(u32),
}

/// 마지막 전체 무효화 이후 내용이 달라질 수 있는 쪽만 별도로 기록한다.
/// 캐시에서 트리가 축출돼도 이전 쪽의 래스터가 유효할 수 있어 슬롯과 수명을 분리한다.
#[derive(Default)]
struct PageGenerations {
    sequence: u64,
    baseline: u64,
    changed: HashMap<u32, u64>,
}

#[cfg(feature = "wasm-api")]
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ScreenPageChanges {
    revision: String,
    page_count: u32,
    full: bool,
    pages: Vec<u32>,
}

impl PageGenerations {
    fn advance(&mut self) -> u64 {
        self.sequence = self
            .sequence
            .checked_add(1)
            .expect("page generation exhausted");
        self.sequence
    }

    fn invalidate_all(&mut self) {
        self.baseline = self.advance();
        self.changed.clear();
    }

    fn invalidate_page(&mut self, page: u32) {
        let generation = self.advance();
        self.changed.insert(page, generation);
    }
}

/// HWP 문서 핵심 도메인 모델
///
/// 문서 데이터, 레이아웃 상태, 설정, 캐시를 포함한다.
/// WASM 바인딩 없이 순수 Rust 타입만 사용한다.
pub struct DocumentCore {
    /// IR 문서
    pub(crate) document: Document,
    pub(crate) target_ids: crate::model::identity::TargetIds,
    /// 페이지 분할 결과
    pub(crate) pagination: Vec<PaginationResult>,
    pub(crate) viewport_layout: Option<ViewportLayout>,
    /// 해소된 스타일 세트
    pub(crate) styles: ResolvedStyleSet,
    native_pua_fonts: std::sync::Arc<crate::renderer::native_pua_fonts::NativePuaFonts>,
    pub(crate) canvas_metrics: Option<canvas_metrics::CanvasMetricSession>,
    // Preserve request identity across document and font-session replacement.
    last_canvas_metric_ticket: u64,
    pub(crate) legacy_font_outlines: crate::renderer::legacy_font_outline::HftOutlineFonts,
    pub(crate) metafile_fonts: crate::paint::metafile_fonts::MetafileFonts,
    pub(crate) font_environment: Option<crate::renderer::font_environment::FontEnvironment>,
    pub(crate) host_font_environment: Option<host_font_environment::HostFontEnvironment>,
    /// 구역별 구성된 문단 목록
    pub(crate) composed: Vec<Vec<ComposedParagraph>>,
    /// 거절하지 않고 넘어간 내부 불일치. 한 줄에 검사 종류와 숫자만 담는다(문서 글은 담지 않는다).
    /// 호스트가 [`Self::take_diagnostics`] 로 비워 배경 오류 보고로 보낸다.
    diagnostics: RefCell<Vec<String>>,
    /// [#2308] source IR로부터 재생성되는 revision 기반 render normalization state.
    /// #2004 immutable compatibility projection과 #2195 sparse width overlay를 소유하며,
    /// **원본 `document`는 무손상**이고 deferred edit은 projection을 직접 mirror하지 않는다.
    pub(crate) render_normalization: RenderNormalizationState,
    /// DPI
    pub(crate) dpi: f64,
    /// 대체 폰트 경로
    pub(crate) fallback_font: String,
    /// 레이아웃 엔진 (자동 번호 카운터 포함)
    pub(crate) layout_engine: LayoutEngine,
    /// 내부 클립보드
    pub(crate) clipboard: Option<ClipboardData>,
    /// 표 셀 행/열 바꿈 복사 버퍼
    pub(crate) table_transpose_clipboard: Option<TableTransposeClipboard>,
    /// 행/열 바꿈 복사 버퍼의 둘째 자리. `swap_table_transpose_clipboard_native`로 맞바꿔
    /// 자동화처럼 다른 주체가 사용자의 버퍼를 덮지 않고 자기 복사를 따로 둔다.
    pub(crate) aside_table_transpose_clipboard: Option<TableTransposeClipboard>,
    /// [Task #1161] 떠 있는 개체(treat_as_char=false) 반복 붙여넣기 cascade 카운터.
    /// 새 컨트롤 복사 시 0 으로 리셋, 붙여넣기마다 +1 하여 위치 오프셋 누적(한컴 정합).
    pub(crate) paste_cascade_count: u32,
    /// `saveInternalClipboard`가 비켜 둔 클립보드. 겹친 빌림을 위해 쌓는다.
    pub(crate) saved_clipboards: Vec<SavedClipboard>,
    /// 문단부호(¶) 표시 여부
    pub(crate) show_paragraph_marks: bool,
    /// [#4709] SVG 출력에 배치 메트릭 face 주석(data-metric-font) 부착 여부 (옵트인)
    pub(crate) annotate_metric_font: bool,
    /// 조판부호 표시 여부 (개체 마커 [표]/[그림] 등, 문단부호 포함)
    pub(crate) show_control_codes: bool,
    /// 투명선 표시 여부
    pub(crate) show_transparent_borders: bool,
    /// 편집 화면에 그림을 그릴지(한컴 보기 > 그림). 끄면 그림 자리만 표시한다.
    pub(crate) show_pictures: bool,
    /// 편집 화면만 고대비 색으로 그릴지(한컴 보기 > 컬러/회색조 > 사용자 색). 인쇄는 끄고 그린다.
    pub(crate) user_colors: Option<crate::renderer::user_colors::UserColors>,
    /// 편집 화면의 바탕쪽을 흐리게 그릴지(한컴: 편집 화면에서는 본문보다 흐리게, 인쇄는 본래 모양)
    pub(crate) dim_master_pages: bool,
    /// 잘림 보기 (body/셀 클리핑 활성화 여부)
    pub(crate) clip_enabled: bool,
    /// 디버그 오버레이 표시 여부 (문단/표 경계 + pi/ci 라벨)
    pub(crate) debug_overlay: bool,
    /// LINE_SEG vpos-reset 강제 분리 적용 여부 (페이지네이션 옵션)
    pub(crate) respect_vpos_reset: bool,
    /// 한글 2024 계열 조판 에뮬레이션 opt-in (세션 설정, CLI `--compat 2024`).
    /// 문서 출처가 아니므로 provenance 가 아닌 여기서 들고,
    /// [`Self::effective_layout_profile`] 이 profile 에 합성한다.
    pub(crate) hangul2024_compat: bool,
    pub(crate) print_png_rgb555: Option<bool>,
    pub(crate) print_bmp_full_color: bool,
    print_job_context: Option<PrintJobContext>,
    /// 구역별 표 측정 데이터 (페이지네이션 결과 보존)
    pub(crate) measured_tables: Vec<Vec<MeasuredTable>>,
    /// 구역별 dirty 플래그 (true = 재페이지네이션 필요)
    pub(crate) dirty_sections: Vec<bool>,
    /// 구역별 측정 캐시 (증분 측정용)
    pub(crate) measured_sections: Vec<MeasuredSection>,
    /// 크기 조절·셀 높이 명령이 표 높이를 정한 표 (구역, 문단, 컨트롤). 다음 쪽 나누기가 그 높이를 행
    /// 내용으로 다시 맞추지 않고 비운다.
    pub(crate) held_table_heights: std::collections::HashSet<(usize, usize, usize)>,
    /// 간격이나 크기를 바꾼 간격 있는 본문 표. 다음 쪽 나누기 뒤에 여러 쪽에 걸친 표의 높이를 첫 쪽 조각으로 적는다.
    pub(crate) resized_spaced_tables: std::collections::HashSet<(usize, usize, usize)>,
    /// 표 표지마다 줄·칸을 넣고 지우기 전의 높이와 마지막 높이(`follow_structure_height`).
    pub(crate) structure_heights: std::collections::HashMap<u64, tac_host_rows::StructureHeight>,
    /// 문서를 불러왔을 때 여러 쪽에 걸쳐 있던 본문 표의 표지. 한컴이 적은 첫 쪽 조각의 높이를 지킨다.
    pub(crate) split_when_loaded: std::collections::HashSet<u64>,
    /// 칸·글상자 안 떠 있는 개체를 고른 채 붙이는 중이다. 한컴 12.30처럼 붙인 글을 그 앵커 앞에 둔다.
    /// 캐럿 자리에 친 글은 앵커 뒤로 가므로(`insert_text_at_slot`) 붙이는 쪽이 켜고 끈다.
    pub(crate) paste_before_object: bool,
    /// 문서를 표 칸·글상자에 끼워 넣는 중이다. 한컴 12.30처럼 끼운 문단의 머리말·꼬리말을 함께 넣는다.
    /// 보통 붙이기는 본문의 머리말·꼬리말을 칸에 들이지 않으므로 끼워 넣는 쪽이 켜고 끈다.
    pub(crate) paste_keeps_header_footer: bool,
    /// 문서에서 없앤 변경 기록의 번호를 없앤 차례로 적는다. 번호는 저마다 없앨 때의 순번이다. 담아 둔 조각의 기록
    /// 번호를 문서에 맞추는 데 쓴다.
    pub(crate) removed_changes: Vec<u32>,
    /// 구역별 문단 dirty 비트맵.
    /// None = 전체 dirty (초기 로드 또는 전체 재구성 시).
    /// Some(vec) = vec[para_idx] = true이면 해당 문단만 재측정.
    pub(crate) dirty_paragraphs: Vec<Option<Vec<bool>>>,
    /// 구역별 문단→단 인덱스 매핑 (페이지네이션에서 결정)
    /// para_column_map[section_idx][para_idx] = column_index
    pub(crate) para_column_map: Vec<Vec<u16>>,
    /// [#2424] 마지막 deferred cell edit revision. 새 edit가 기존 pagination job을 대체한다.
    pub(crate) deferred_pagination_revision: u64,
    /// [#2424] 아직 full pagination에 반영되지 않은 target descriptor.
    pub(crate) deferred_pagination_descriptor: Option<DeferredPaginationDescriptor>,
    /// [#2424] 공개 pagination과 분리된 shadow continuation job.
    pub(crate) pending_pagination_job: Option<PendingPaginationJob>,
    page_generations: RefCell<PageGenerations>,
    /// 페이지별 렌더 트리 캐시 (지연 구축, 부분 무효화)
    pub(crate) page_tree_cache: RefCell<PageCache<Arc<PageRenderTree>>>,
    /// 화면에 조판부호나 그림 자리표시자가 있을 때만 편집 표시 없는 마지막 한 쪽을 보존한다.
    print_page_tree_cache: RefCell<Option<(u32, Arc<PageRenderTree>)>>,
    /// [#6452] 구역 첫 페이지에 임시 투영한 머리말/꼬리말 편집 tree의 단일-entry 캐시.
    ///
    /// Studio는 한 번에 한 HF 정의만 편집하므로 마지막 `(page, section, header,
    /// apply_to)`만 보존한다. 일반 page cache와 분리해 pagination의 실제 active
    /// header/footer tree를 오염시키지 않는다.
    pub(crate) header_footer_preview_tree_cache:
        RefCell<Option<((u32, usize, bool, u8), Arc<PageRenderTree>)>>,
    /// [Task #2222] 페이지 레이어 트리 JSON 캐시 — (출력옵션 지문, 직렬화 결과).
    /// 이미지 base64 인라인으로 페이지당 1MB 급이라 재직렬화(실측 15ms/회)가
    /// 렌더 자체와 맞먹는다. 편집 무효화는 page_tree_cache 와 동일 지점에서.
    pub(crate) layer_tree_json_cache: RefCell<OutputCache<String>>,
    pub(crate) embedded_font_cache: queries::rendering::EmbeddedFontCache,
    /// 문서의 살아 있는 쪽들이 비트맵 글리프 자원을 재사용한다.
    pub(crate) image_resource_pool: crate::paint::resources::ImageResourcePool,
    /// [#4969 Q3-E5] 페이지 레이어 트리 캐시 — (출력옵션 지문, immutable tree).
    /// page render tree와 같은 세대에서 무효화하며, 페이지당 최근 변형 4개로 제한한다.
    /// Native의 공유 조회는 node·text·image payload를 깊게 복제하지 않는다.
    /// 기존 소유값 조회는 호출자가 독립적으로 수정할 수 있는 clone을 반환한다.
    pub(crate) page_layer_tree_cache: RefCell<OutputCache<Arc<PageLayerTree>>>,
    /// 페이지 시작 전까지 인쇄된 투명 PNG의 순번. 의미 트리와 함께 무효화한다.
    pub(crate) print_alpha_prefix: RefCell<Vec<u8>>,
    /// 인쇄 순서에서 처음 칠하는 쪽, 또는 아직 채우기가 없다고 확인한 쪽 범위.
    print_solid_fill_prefix: Cell<PrintSolidFillPrefix>,
    /// 그림 신원 키(`imageKey`)의 문서 단위 세대 번호 (Task #3315).
    ///
    /// `bin_data_id` 는 append-only 라 세션 중 id→바이트가 안정하지만, undo 스냅샷
    /// 복원은 문서를 통째로 갈아끼워 같은 id 가 다른 바이트를 가리키게 만들 수 있다.
    /// 그래서 그림을 새로 등록할 때와 스냅샷을 되돌릴 때 세대를 올린다.
    pub(crate) bin_data_epoch: u32,
    /// [#8941] 불러온 원본이 처음부터 참조 없이 지니고 있던 `BinData` 의 보존 키.
    ///
    /// HWPX 저장은 편집으로 참조가 끊긴 그림만 버리고, 이 항목들은 원본 그대로 옮긴다.
    pub(crate) loaded_unreferenced_bin_data: BinDataRetention,
    /// Batch 모드 플래그 — true이면 paginate() 스킵
    pub(crate) batch_mode: bool,
    /// 주석이 바뀌어 다음 쪽 배정 뒤 쪽마다 새로 시작하는 각주 번호를 다시 매길 구역.
    pub(crate) page_footnote_sections: std::collections::BTreeSet<usize>,
    /// 셀 문단 서식으로 무효화된 vpos. RowBreak 조각별 첫 변경부터 한 번만 갱신한다.
    pub(crate) pending_cell_format_vpos: bool,
    /// 셀 경로로 바탕쪽을 고쳤다. HWP 저장이 읽는 문단의 구역 정의에 아직 옮기지 않았다.
    pub(crate) master_page_sync_pending: bool,
    /// 이벤트 로그 (Command 실행 시 누적)
    pub(crate) event_log: Vec<DocumentEvent>,
    /// 글상자 오버플로우 연결 캐시 (섹션별, 지연 계산)
    pub(crate) overflow_links_cache:
        RefCell<HashMap<usize, Vec<queries::doc_tree_nav::OverflowLink>>>,
    /// Undo/Redo용 Document 스냅샷 저장소 (ID → Document 클론)
    snapshot_store: Vec<DocumentSnapshot>,
    /// 진행 중인 묶음 편집은 성공할 때만 되돌리기 이력에 넣는다.
    group_snapshot: Option<DocumentSnapshot>,
    /// 다음 스냅샷 ID
    pub(crate) next_snapshot_id: u32,
    /// [#5769] Undo/Redo용 삭제 조각 저장소 (ID → DeleteFragment).
    /// 스냅샷과 달리 코어가 자동 축출하지 않는다 — TS 히스토리의 discard 계약 참조.
    pub(crate) fragment_store: Vec<(u32, commands::delete_fragment::DeleteFragment)>,
    /// 편집 앞에 맡겨 아직 돌려주지 않은 자리들
    pub(crate) position_captures: Vec<commands::kept_positions::PositionCapture>,
    pub(crate) next_position_capture_id: u32,
    /// 다음 삭제 조각 ID
    pub(crate) next_fragment_id: u32,
    /// [#5769] Stage 4 구역 raw 저널 (ID → SectionRawCapture).
    /// 조각 저장소와 ID 계열을 나눈다. 자동 축출 없음 — discardSectionRaw 계약.
    pub(crate) section_raw_store: Vec<(u32, commands::section_raw_journal::SectionRawCapture)>,
    /// 다음 구역 raw 캡처 ID
    pub(crate) next_section_raw_id: u32,
    pub(crate) border_paint_store: Vec<(u32, commands::border_paint_edit::BorderPaintUndo)>,
    pub(crate) next_border_paint_id: u32,
    /// 그림 크기 변경의 원본 변환 상태. 문서/이미지 전체는 복제하지 않는다.
    pub(crate) picture_transform_store: Vec<(
        u32,
        commands::picture_transform_journal::PictureTransformCapture,
    )>,
    pub(crate) next_picture_transform_id: u32,
    /// 머리말/꼬리말 감추기: (global_page_index, is_header) 조합
    pub(crate) hidden_header_footer: std::collections::HashSet<(u32, bool)>,
    /// 같은 구역·종류·적용 범위에 정의가 여럿이면 이 쪽에 표시한 부호를 편집한다.
    header_footer_edit_page: Option<u32>,
    /// 파일 이름 (머리말/꼬리말 필드 치환용)
    pub(crate) file_name: String,
    /// 현재 활성 필드 위치 (커서가 진입한 누름틀 — 안내문 렌더링 스킵용)
    /// (section_idx, para_idx, field_control_idx)
    pub(crate) active_field: Option<ActiveFieldInfo>,
    /// 캐럿이 끝 바깥에 선 누름틀. 활성 누름틀이 없을 때 그 자리에 친 글은 빈 누름틀에도 들지 않는다.
    pub(crate) exited_field: Option<ActiveFieldInfo>,
    /// 구역별 문단 인덱스 오프셋 (삽입=+N, 삭제=-N, 페이지네이션 수렴 감지용)
    /// paginate() 후 리셋.
    pub(crate) para_offset: Vec<i32>,
    /// 원본 파일 형식 — 저장 시 형식 분기용
    pub(crate) source_format: crate::parser::FileFormat,
    /// 손상된 곳을 빼고 읽을 수 있는 부분만 연 문서인지.
    partially_read: bool,
    /// 내용을 하나도 읽지 못한 패키지 파일의 이름.
    missing_parts: Vec<String>,
    /// 열 때 미룬 그림·개체 확인. 위 두 값은 이것까지 마치는 `is_partially_read()`·`missing_parts()`로 읽는다.
    bin_data_check: std::sync::Mutex<crate::parser::BinDataCheck>,
    /// HML 입력에서만 유지되는 버전·인코딩·손실 진단.
    pub(crate) hml_metadata: Option<crate::parser::HmlImportMetadata>,
    /// PDF 가져오기 당시의 원본 쪽 대응·미지원 진단. 편집 후 현재 페이지 번호와 구분한다.
    #[cfg(feature = "pdf-import")]
    pub(crate) pdf_metadata: Option<crate::parser::pdf::PdfImportMetadata>,
    /// HWPX 비표준 감지 등 문서 검증 경고.
    /// `from_bytes` 에서 자동 생성되며, 사용자 고지·선택적 reflow 에 사용 (#177).
    pub(crate) validation_report: validation::ValidationReport,
}

impl DocumentCore {
    /// 지정한 쪽의 머리말·꼬리말을 편집한다. 다른 쪽을 잠시 읽은 뒤 원래 쪽으로 돌아갈 수 있게 이전 쪽을 돌려준다.
    pub fn set_header_footer_edit_page_native(&mut self, page: Option<u32>) -> Option<u32> {
        std::mem::replace(&mut self.header_footer_edit_page, page)
    }

    /// 구역에서 지정한 머리말/꼬리말 정의의 원본 control 위치를 찾는다.
    ///
    /// 편집 command와 대표 페이지 renderer가 반드시 이 resolver를 공유해야 한다
    /// (#6453). 편집할 쪽을 지정하지 않은 경우 같은 종류·적용 범위의 첫 부호를 사용한다.
    pub(crate) fn find_header_footer_control(
        &self,
        section_idx: usize,
        is_header: bool,
        apply_to: HeaderFooterApply,
    ) -> Option<(usize, usize)> {
        let section = self.document.sections.get(section_idx)?;
        let matches = |control: &Control| match control {
            Control::Header(header) => is_header && header.apply_to == apply_to,
            Control::Footer(footer) => !is_header && footer.apply_to == apply_to,
            _ => false,
        };
        let selected = self
            .header_footer_edit_page
            .and_then(|number| self.find_page(number).ok().map(|(page, _, _)| page));
        let active = selected.and_then(|page| {
            if is_header {
                page.active_header.as_ref()
            } else {
                page.active_footer.as_ref()
            }
        });
        if let Some(target) = active.filter(|target| {
            target.source_section_index == section_idx
                && target.table_path.is_empty()
                && section
                    .paragraphs
                    .get(target.para_index)
                    .and_then(|p| p.controls.get(target.control_index))
                    .is_some_and(matches)
        }) {
            return Some((target.para_index, target.control_index));
        }
        // 홀짝 전용 부호에 가려졌어도 양쪽 부호는 그 문단부터 적용된다.
        // 고른 쪽까지 나온 부호 중 같은 범위의 마지막 부호를 찾는다.
        // 다음 구역에 이어진 부호를 편집할 때는 원본 구역 끝에서 적용하던 범위를 따른다.
        let source = selected.and_then(|page| {
            if page.section_index == section_idx {
                Some(page)
            } else if page.section_index > section_idx
                && active.is_some_and(|target| target.source_section_index == section_idx)
            {
                self.pagination.get(section_idx)?.pages.last()
            } else {
                None
            }
        });
        if let Some(page) = source {
            let carried = self.pagination[section_idx]
                .pages
                .get(page.page_index as usize + 1)
                .and_then(|next| {
                    crate::renderer::pagination::stored_host_line_before_deferred_float(
                        page,
                        next,
                        &section.paragraphs,
                    )
                });
            let last = page.header_footer_last_paragraph(carried).unwrap_or(0);
            return section
                .paragraphs
                .iter()
                .enumerate()
                .take(last.saturating_add(1))
                .rev()
                .find_map(|(i, p)| p.controls.iter().rposition(matches).map(|index| (i, index)));
        }
        section
            .paragraphs
            .iter()
            .enumerate()
            .find_map(|(i, p)| p.controls.iter().position(matches).map(|index| (i, index)))
    }

    /// [`find_header_footer_control`](Self::find_header_footer_control)에 표 칸·글상자 문단에 든 부호까지
    /// 더한 자리. 글을 읽고 고치는 command가 쓴다.
    ///
    /// 한/글 12.30은 표 칸·글상자에 끼운 문서의 머리말·꼬리말을 그 칸·글상자 문단에 두고 쪽에는 본문에 둔
    /// 것처럼 그린다(2026-12-23 Mac 저장본·PDF). 고른 쪽에 그린 부호가 칸·글상자 안의 것이면 그것을, 아니면
    /// 본문 문단 직속 부호를, 그것도 없으면 구역에서 처음 나오는 칸·글상자 안 부호를 쓴다.
    pub(crate) fn find_header_footer_ref(
        &self,
        section_idx: usize,
        is_header: bool,
        apply_to: HeaderFooterApply,
    ) -> Option<crate::renderer::pagination::HeaderFooterRef> {
        use crate::renderer::pagination::{
            collect_header_footer_controls_with_storage, resolve_header_footer_control,
            HeaderFooterRef,
        };
        let section = self.document.sections.get(section_idx)?;
        let matches = |control: &Control| match control {
            Control::Header(header) => is_header && header.apply_to == apply_to,
            Control::Footer(footer) => !is_header && footer.apply_to == apply_to,
            _ => false,
        };
        let drawn = self
            .header_footer_edit_page
            .and_then(|number| self.find_page(number).ok().map(|(page, _, _)| page))
            .and_then(|page| {
                if is_header {
                    page.active_header.as_ref()
                } else {
                    page.active_footer.as_ref()
                }
            })
            .filter(|target| {
                target.source_section_index == section_idx
                    && !target.table_path.is_empty()
                    && resolve_header_footer_control(&section.paragraphs, target)
                        .is_some_and(matches)
            });
        if let Some(target) = drawn {
            return Some(target.clone());
        }
        if let Some((para_index, control_index)) =
            self.find_header_footer_control(section_idx, is_header, apply_to)
        {
            return Some(HeaderFooterRef {
                para_index,
                control_index,
                source_section_index: section_idx,
                table_path: Vec::new(),
            });
        }
        let (entries, _) = match collect_header_footer_controls_with_storage(
            &section.paragraphs,
            section_idx,
            &crate::storage::Unbounded,
        ) {
            Ok(found) => found,
            Err(never) => match never {},
        };
        entries
            .into_iter()
            .find(|(_, target, header, apply)| {
                *header == is_header && *apply == apply_to && !target.table_path.is_empty()
            })
            .map(|(_, target, _, _)| target)
    }

    /// [`find_header_footer_ref`](Self::find_header_footer_ref)가 찾은 머리말·꼬리말의 문단들.
    pub(crate) fn header_footer_paragraphs(
        &self,
        section_idx: usize,
        is_header: bool,
        apply_to: HeaderFooterApply,
    ) -> Option<&Vec<Paragraph>> {
        let target = self.find_header_footer_ref(section_idx, is_header, apply_to)?;
        match crate::renderer::pagination::resolve_header_footer_control(
            &self.document.sections[section_idx].paragraphs,
            &target,
        )? {
            Control::Header(header) => Some(&header.paragraphs),
            Control::Footer(footer) => Some(&footer.paragraphs),
            _ => None,
        }
    }

    /// [`header_footer_paragraphs`](Self::header_footer_paragraphs)의 고치는 쪽.
    pub(crate) fn header_footer_paragraphs_mut(
        &mut self,
        section_idx: usize,
        is_header: bool,
        apply_to: HeaderFooterApply,
    ) -> Option<&mut Vec<Paragraph>> {
        let target = self.find_header_footer_ref(section_idx, is_header, apply_to)?;
        match crate::renderer::pagination::resolve_header_footer_control_mut(
            &mut self.document.sections[section_idx].paragraphs,
            &target,
        )? {
            Control::Header(header) => Some(&mut header.paragraphs),
            Control::Footer(footer) => Some(&mut footer.paragraphs),
            _ => None,
        }
    }
}

/// `DocumentCore` 는 스레드 경계 너머로 소유될 수 있어야 한다 — native 소비자(MCP 서버,
/// 워커 풀)가 `Mutex<DocumentCore>` 를 다른 스레드로 보낸다. 내부 캐시 어딘가에 `Rc` 나
/// 다른 `!Send` 타입이 들어오면 이 단언이 컴파일 타임에 깨진다.
/// 내부 가변성(`Cell`/`RefCell`)은 `!Sync` 만 만들 뿐 `Send` 는 유지하므로 여기서 의도대로 통과한다.
#[cfg(not(target_arch = "wasm32"))]
const _: () = {
    const fn assert_send<T: Send>() {}
    assert_send::<DocumentCore>();
};

/// 활성 필드 위치 정보
#[derive(Debug, Clone, PartialEq)]
pub struct ActiveFieldInfo {
    pub section_idx: usize,
    /// 본문 문단 번호. 셀 내부이면 최상위 표/글상자를 담은 본문 부모 문단이다.
    pub para_idx: usize,
    /// field_ranges의 control_idx (controls[] 내 Field 컨트롤 인덱스)
    pub control_idx: usize,
    /// 셀 내부 필드이면 (컨트롤, 셀, 셀 문단) 번호로 이루어진 전체 경로.
    /// 본문 부모 문단은 para_idx, 마지막 셀 문단은 경로의 마지막 요소가 구분한다.
    pub cell_path: Option<Vec<(usize, usize, usize)>>,
}

impl DocumentCore {
    /// 쪽을 그리는 조판 엔진의 주소 키 메모가 쥔 키 가운데 문서 원본과 정규화 사본
    /// 밖의 주소 수. 복제본의 주소가 키로 남으면 해제 뒤 다른 개체가 그 값을 읽는다.
    pub fn layout_memo_keys_outside_source(&self) -> usize {
        self.layout_engine.memo_keys_outside_source()
    }

    /// 총 페이지 수를 반환한다.
    pub fn page_count(&self) -> u32 {
        self.pagination
            .iter()
            .map(|pr| pr.pages.len() as u32)
            .sum::<u32>()
            .max(1)
    }

    /// 같은 코어의 화면 쪽을 다시 그려야 하는지 판정하는 세대다.
    /// 쪽 이동 등 영향 범위가 불확실하면 모든 쪽이 전진한다. 조회는 쪽을 만들지
    /// 않으며 유효한 쪽 번호, 문서 세션과 글꼴 세대는 호출자가 별도로 확인한다.
    pub fn page_generation(&self, page: u32) -> u64 {
        let generations = self.page_generations.borrow();
        generations
            .changed
            .get(&page)
            .copied()
            .unwrap_or(generations.baseline)
    }

    /// 같은 문서의 화면 쪽 무효화를 조회한다. 쪽마다 마지막 세대만 필요하므로
    /// 조회해도 다른 소비자나 이전 토큰의 변경 내역은 소모되지 않는다.
    #[cfg(feature = "wasm-api")]
    pub(crate) fn screen_page_changes(&self, since: Option<u64>) -> ScreenPageChanges {
        let page_count = self.page_count();
        let generations = self.page_generations.borrow();
        let since = since.filter(|rev| (generations.baseline..=generations.sequence).contains(rev));
        let mut pages = Vec::new();
        if let Some(rev) = since.filter(|&rev| rev < generations.sequence) {
            for (&page, &generation) in &generations.changed {
                if generation > rev && page < page_count {
                    pages.push(page);
                }
            }
            pages.sort_unstable();
        }
        ScreenPageChanges {
            revision: generations.sequence.to_string(),
            page_count,
            full: since.is_none(),
            pages,
        }
    }

    /// 문서 정보를 JSON 문자열로 반환한다.
    pub fn get_document_info(&self) -> String {
        use crate::renderer::style_resolver::lookup_font_name_in_environment;

        let mut fonts = std::collections::BTreeSet::new();
        if let Some(default) =
            crate::renderer::style_resolver::missing_latin_default(&self.document)
        {
            // 표시·측정에 쓰는 기본 face도 같은 브라우저 준비 경로로 공급한다.
            fonts.insert(default.to_string());
        }
        let mut font_substitutions = std::collections::BTreeSet::new();
        let environment = self.resolved_font_environment();
        for (lang_idx, lang_fonts) in self.document.doc_info.font_faces.iter().enumerate() {
            for (font_idx, _) in lang_fonts.iter().enumerate() {
                let decision = lookup_font_name_in_environment(
                    &self.document.doc_info,
                    lang_idx,
                    font_idx as u16,
                    environment,
                );
                // 실제 paint가 소비하는 glyph 공급자도 Studio가 준비해야 한다.
                // primary만 노출하면 측정한 대체 face를 브라우저가 로드하지 못한다.
                fonts.extend(decision.css_family_chain.iter().cloned());
                if let Some(resolved) = decision.normalized_face {
                    fonts.insert(resolved.clone());
                    if decision.environment_profile_id.is_none() {
                        if let Some(substitute) = decision.subst_font {
                            font_substitutions.insert((resolved, substitute));
                        }
                    }
                }
            }
        }
        let legacy_symbols = self.document.uses_legacy_body_symbols();
        for section in &self.document.sections {
            queries::content_fonts::collect(&section.paragraphs, &mut fonts, legacy_symbols);
            for master in &section.section_def.master_pages {
                queries::content_fonts::collect(&master.paragraphs, &mut fonts, legacy_symbols);
            }
        }
        let fonts_json: Vec<String> = fonts
            .iter()
            .map(|f| {
                // 폰트 이름의 특수문자를 JSON 이스케이프 처리
                let escaped: String = f
                    .chars()
                    .flat_map(|c| match c {
                        '"' => vec!['\\', '"'],
                        '\\' => vec!['\\', '\\'],
                        '\n' => vec!['\\', 'n'],
                        '\r' => vec!['\\', 'r'],
                        '\t' => vec!['\\', 't'],
                        c if c < '\x20' => vec![],
                        c => vec![c],
                    })
                    .collect();
                format!("\"{}\"", escaped)
            })
            .collect();

        let escaped_fallback: String = self
            .fallback_font
            .chars()
            .flat_map(|c| match c {
                '"' => vec!['\\', '"'],
                '\\' => vec!['\\', '\\'],
                c => vec![c],
            })
            .collect();
        let font_substitutions_json =
            serde_json::to_string(&font_substitutions).unwrap_or_else(|_| "[]".to_string());
        format!(
            "{{\"version\":\"{}.{}.{}.{}\",\"sectionCount\":{},\"pageCount\":{},\"encrypted\":{},\"hwp3Variant\":{},\"fallbackFont\":\"{}\",\"fontsUsed\":[{}],\"fontSubstitutions\":{}}}",
            self.document.header.version.major,
            self.document.header.version.minor,
            self.document.header.version.build,
            self.document.header.version.revision,
            self.document.sections.len(),
            self.page_count(),
            self.document.header.encrypted,
            self.document.layout_profile().hwp3_layout(),
            escaped_fallback,
            fonts_json.join(","),
            font_substitutions_json,
        )
    }

    /// 내부 불일치 한 줄을 남긴다. 같은 줄은 한 번만, 비울 때까지 [`MAX_DIAGNOSTICS`]줄까지 둔다.
    pub(crate) fn record_diagnostic(&self, line: String) {
        let mut lines = self.diagnostics.borrow_mut();
        if lines.len() < MAX_DIAGNOSTICS && !lines.contains(&line) {
            lines.push(line);
        }
    }

    /// 남은 내부 불일치 줄을 돌려주고 비운다.
    pub fn take_diagnostics(&self) -> Vec<String> {
        self.diagnostics.take()
    }

    /// 이벤트 로그를 JSON 배열로 직렬화한다.
    pub fn serialize_event_log(&self) -> String {
        crate::model::event::serialize_event_log(&self.event_log)
    }

    /// 세션 설정(호환 모드)을 합성한 유효 레이아웃 프로필.
    ///
    /// 조판·레이아웃에 profile 을 공급하는 지점은 `document.layout_profile()`
    /// 직접 호출 대신 이것을 쓴다. 출처 유도는 여전히
    /// `Document::layout_profile` 이 단일 소유한다.
    pub(crate) fn effective_layout_profile(
        &self,
    ) -> crate::model::provenance::LayoutCompatibilityProfile {
        self.document
            .layout_profile()
            .with_hangul2024_layout(self.hangul2024_compat)
    }

    /// Rebuild the resolved-style aggregate with the document format's style
    /// normalization. Layout provenance remains in `Document::layout_profile`
    /// and is passed separately to cache-admission consumers.
    pub(crate) fn resolve_render_styles(&self) -> ResolvedStyleSet {
        let mut styles = crate::renderer::style_resolver::resolve_styles_with_environment(
            &self.document,
            self.dpi,
            self.resolved_font_environment(),
            self.effective_layout_profile(),
        );
        styles.native_pua_fonts = self.native_pua_fonts.clone();
        styles
    }

    pub(crate) fn rebuild_resolved_styles(&mut self) -> bool {
        let equation_sections = crate::renderer::equation::declared_frame::set_generation(
            &mut self.document,
            self.hangul2024_compat,
        );
        // 줄을 다시 구성해도 선택 측정에 이전 세대의 셀 높이가 남을 수 있다.
        // 수식 소유 구역만 문단과 표를 함께 다시 측정한다.
        for &index in &equation_sections {
            if let Some(bits) = self.dirty_paragraphs.get_mut(index) {
                *bits = None;
            }
        }
        // 정규화한 줄과 인라인 프레임은 현재 글꼴 메트릭·DPI에서 파생된다.
        // source revision이 같아도 스타일 재해소 뒤에는 이전 투영을 재사용하지 않는다.
        self.render_normalization.sections.fill_with(|| None);
        self.styles = self.resolve_render_styles();
        self.styles.supplemental_metrics = self
            .canvas_metrics
            .as_ref()
            .and_then(canvas_metrics::CanvasMetricSession::active_snapshot);
        // [#7436] 번호 문자열은 문단 모양·번호 정의에서 정해지므로 스타일과 함께 다시 계산한다.
        // 문서를 열 때의 재조판(저장 줄 없는 문단)도 번호 폭을 알고 줄을 나눈다.
        crate::renderer::layout::assign_numbering_markers(
            &mut self.document.sections,
            &self.styles,
        );
        !equation_sections.is_empty()
    }

    /// 호환 전환 양방향 모두 2024 쪽의 글꼴 선택으로 저장 줄 변경 대상을 찾는다.
    /// 다른 구역의 저장 문단 위치와 편집용 정규화 이력은 보존한다.
    fn invalidate_inline_table_advances(&mut self) {
        if !self.styles.stored_rows_before_hancom_2024 {
            return;
        }
        for index in 0..self.document.sections.len() {
            let affected = self.document.sections[index]
                .paragraphs
                .iter()
                .flat_map(|para| &para.controls)
                .any(|control| {
                    matches!(control, Control::Table(table) if
                        crate::renderer::composer::inline_table_advances_changed(
                            table, &self.styles, &crate::storage::Unbounded,
                        ).unwrap())
                });
            if affected {
                self.invalidate_render_normalization_section(index);
                if let Some(bits) = self.dirty_paragraphs.get_mut(index) {
                    *bits = None;
                }
            }
        }
    }

    /// 한글 2024 계열 조판 에뮬레이션을 켜거나 끈다.
    /// 변경 시 페이지네이션 결과가 달라지므로 모든 섹션을 재페이지네이션한다.
    pub fn set_hangul2024_compat(&mut self, enabled: bool) {
        if self.hangul2024_compat != enabled {
            let previous_script_metrics = self.styles.script_metrics;
            if !enabled {
                self.invalidate_inline_table_advances();
            }
            self.hangul2024_compat = enabled;
            let equation_frames_changed = self.rebuild_resolved_styles();
            if equation_frames_changed || previous_script_metrics != self.styles.script_metrics {
                self.recompose_all_with_horizontal_shaping();
            }
            // 조판 세대가 바뀌면 저장 줄의 재사용 여부도 달라진다. 구역만
            // 갱신하면 선택 측정이 이전 세대의 문단과 표 높이를 다시 쓴다.
            self.dirty_sections.fill(true);
            if enabled {
                self.invalidate_inline_table_advances();
            }
            self.invalidate_page_tree_cache();
            self.paginate();
        }
    }

    /// Print JPEG 변환에 원본 24·32비트 BI_RGB DIB의 색을 사용한다.
    pub fn set_print_bmp_full_color(&mut self, enabled: bool) {
        if self.print_bmp_full_color != enabled {
            self.print_bmp_full_color = enabled;
            self.invalidate_page_tree_cache();
        }
    }

    /// 한컴 Print 장치의 PNG 압축 전 색상 변환을 조판 세대와 별도로 지정한다.
    pub fn set_print_png_rgb555(&mut self, enabled: bool) {
        self.set_print_png_color_policy(enabled.then_some(true));
    }

    /// Print JPEG 전달 시 불투명 PNG의 원본 RGB를 유지한다.
    pub fn set_print_png_full_color(&mut self, enabled: bool) {
        self.set_print_png_color_policy(enabled.then_some(false));
    }

    fn set_print_png_color_policy(&mut self, rgb555: Option<bool>) {
        if self.print_png_rgb555 != rgb555 {
            self.print_png_rgb555 = rgb555;
            self.invalidate_page_tree_cache();
        }
    }

    /// 같은 인쇄 작업에서 사용할 파일명·현지 시각을 전달한다.
    pub fn set_print_job_context(&mut self, context: Option<PrintJobContext>) {
        if self.print_job_context != context {
            self.print_job_context = context;
            self.layer_tree_json_cache.borrow_mut().clear();
            self.page_layer_tree_cache.borrow_mut().clear();
        }
    }

    /// DPI를 설정하고 스타일을 재해소한 후 재페이지네이션한다.
    pub fn set_dpi(&mut self, dpi: f64) {
        self.dpi = dpi;
        self.rebuild_resolved_styles();
        self.paginate();
    }

    /// 빈 문서를 생성한다 (테스트/미리보기용).
    pub fn new_empty() -> Self {
        DocumentCore {
            target_ids: Default::default(),
            document: Document::default(),
            pagination: Vec::new(),
            styles: ResolvedStyleSet::default(),
            native_pua_fonts: Default::default(),
            canvas_metrics: None,
            last_canvas_metric_ticket: 0,
            legacy_font_outlines: Default::default(),
            metafile_fonts: Default::default(),
            font_environment: None,
            host_font_environment: None,
            composed: Vec::new(),
            diagnostics: RefCell::default(),
            render_normalization: RenderNormalizationState::default(),
            dpi: DEFAULT_DPI,
            fallback_font: DEFAULT_FALLBACK_FONT.to_string(),
            layout_engine: LayoutEngine::new(DEFAULT_DPI),
            clipboard: None,
            table_transpose_clipboard: None,
            aside_table_transpose_clipboard: None,
            paste_cascade_count: 0,
            saved_clipboards: Vec::new(),
            show_paragraph_marks: false,
            annotate_metric_font: false,
            show_control_codes: false,
            show_transparent_borders: false,
            show_pictures: true,
            user_colors: None,
            dim_master_pages: false,
            clip_enabled: true,
            debug_overlay: false,
            respect_vpos_reset: false,
            hangul2024_compat: false,
            print_png_rgb555: None,
            print_bmp_full_color: false,
            print_job_context: None,
            measured_tables: Vec::new(),
            dirty_sections: Vec::new(),
            measured_sections: Vec::new(),
            held_table_heights: Default::default(),
            resized_spaced_tables: Default::default(),
            structure_heights: Default::default(),
            split_when_loaded: Default::default(),
            paste_before_object: false,
            paste_keeps_header_footer: false,
            removed_changes: Vec::new(),
            dirty_paragraphs: Vec::new(),
            para_column_map: Vec::new(),
            deferred_pagination_revision: 0,
            deferred_pagination_descriptor: None,
            pending_pagination_job: None,
            viewport_layout: None,
            page_generations: Default::default(),
            page_tree_cache: RefCell::new(PageCache::new(PAGE_TREE_BUDGET)),
            print_page_tree_cache: RefCell::new(None),
            header_footer_preview_tree_cache: RefCell::new(None),
            layer_tree_json_cache: RefCell::new(PageCache::new(LAYER_JSON_BUDGET)),
            page_layer_tree_cache: RefCell::new(PageCache::new(LAYER_TREE_BUDGET)),
            embedded_font_cache: Default::default(),
            image_resource_pool: Default::default(),
            print_alpha_prefix: RefCell::new(Vec::new()),
            print_solid_fill_prefix: Cell::new(PrintSolidFillPrefix::NoFillBefore(0)),
            bin_data_epoch: 0,
            loaded_unreferenced_bin_data: Default::default(),
            batch_mode: false,
            page_footnote_sections: Default::default(),
            pending_cell_format_vpos: false,
            master_page_sync_pending: false,
            event_log: Vec::new(),
            overflow_links_cache: RefCell::new(HashMap::new()),
            snapshot_store: Vec::new(),
            group_snapshot: None,
            next_snapshot_id: 0,
            fragment_store: Vec::new(),
            position_captures: Vec::new(),
            next_position_capture_id: 0,
            next_fragment_id: 0,
            section_raw_store: Vec::new(),
            next_section_raw_id: 0,
            border_paint_store: Vec::new(),
            next_border_paint_id: 0,
            picture_transform_store: Vec::new(),
            next_picture_transform_id: 0,
            hidden_header_footer: std::collections::HashSet::new(),
            header_footer_edit_page: None,
            file_name: String::new(),
            active_field: None,
            exited_field: None,
            para_offset: Vec::new(),
            source_format: crate::parser::FileFormat::Hwp,
            partially_read: false,
            missing_parts: Vec::new(),
            bin_data_check: Default::default(),
            hml_metadata: None,
            #[cfg(feature = "pdf-import")]
            pdf_metadata: None,
            validation_report: validation::ValidationReport::new(),
        }
    }

    /// HML 열기 메타데이터. 다른 입력 포맷은 `None`이다.
    pub fn hml_metadata(&self) -> Option<&crate::parser::HmlImportMetadata> {
        self.hml_metadata.as_ref()
    }

    /// PDF를 가져온 시점의 진단. HWP/HWPX 저장본 재열기에서는 `None`이다.
    #[cfg(feature = "pdf-import")]
    pub fn pdf_metadata(&self) -> Option<&crate::parser::pdf::PdfImportMetadata> {
        self.pdf_metadata.as_ref()
    }

    /// 문서 검증 리포트에 대한 참조를 반환한다.
    ///
    /// `from_bytes` 시점에 HWPX 비표준 lineseg 감지가 수행되며, 경고가 있으면
    /// 사용자에게 고지되어야 한다. 자동 reflow 는 적용되지 않고 사용자가
    /// 명시적으로 `reflow_linesegs_on_demand()` 를 호출해야 보정된다.
    pub fn validation_report(&self) -> &validation::ValidationReport {
        &self.validation_report
    }
}
