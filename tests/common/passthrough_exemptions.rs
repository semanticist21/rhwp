// 검사 유형: 관계형 소스 가드의 위임 분류. PDF 일치율·실물 px 기대값은 비해당이다.
// 주석 갱신: 2026-12-10 21:27 KST. 직전 변경 cc76150bea (2026-12-08 19:57:54 KST).
/// 무효화하지 않는 `pub fn (&mut self)` 전수 목록 — (파일, 함수, 분류, 근거).
///
/// 파일 경로는 [`SCAN_ROOT`] 기준 상대 경로다. 병합 `devel` 기준 46건(2026-08-30 동결).
const EXEMPT: &[(&str, &str, Exempt, &str)] = &[
    (
        "queries/bookmark_query.rs",
        "table_of_contents_objects_native",
        Exempt::SessionState,
        "번호 순회가 가변 참조를 받을 뿐 개체 번호와 캡션을 읽기만 한다.",
    ),
    (
        "commands/paragraph_block/import/clipboard.rs",
        "import_clipboard_native",
        Exempt::DelegatesTo("import_detached_paragraphs"),
        "본문은 두고 내부 클립보드만 바꾼다. 조각이 쓰는 자원은 공통 경로가 문서 정보에 더하며 DocInfo 원문을 비운다.",
    ),
    (
        "commands/tracked_review.rs",
        "decide_text_change",
        Exempt::DelegatesTo("decide_change"),
        "수락·거절하는 공통 경로가 바뀐 구역의 원문과 DocInfo를 갱신한다.",
    ),
    (
        "commands/tracked_review/boundaries.rs",
        "reverse_own_paragraph_boundary",
        Exempt::DelegatesTo("decide_change"),
        "같은 검토자의 문단 경계 기록은 거절하는 공통 경로가 원문에 반영한다.",
    ),
    (
        "commands/tracked_review/boundaries.rs",
        "record_boundary_before_merge",
        Exempt::DelegatesTo("record_paragraph_boundary"),
        "다음 문단의 정보를 읽고 경계 기록과 원문 갱신을 위임한다.",
    ),
    (
        "commands/textbox_link.rs",
        "link_text_boxes_native",
        Exempt::DelegatesTo("link_text_boxes_at_native"),
        "본문 글상자 연결을 경로 연결 함수에 위임한다. 그 함수가 구역의 raw_stream을 비운다.",
    ),
    (
        "commands/textbox_link.rs",
        "unlink_text_box_native",
        Exempt::DelegatesTo("unlink_text_box_at_native"),
        "본문 글상자 연결 끊기를 경로 끊기 함수에 위임한다. 그 함수가 구역의 raw_stream을 비운다.",
    ),
    (
        "commands/footnote_ops.rs",
        "insert_text_in_footnote_native",
        Exempt::DelegatesTo("insert_text_in_footnote_at_native"),
        "개체 앞 입력으로 개체 뒤 입력 겸용 함수에 위임한다. 그 함수가 구역의 raw_stream을 비운다.",
    ),
    (
        "commands/object_ops/shape.rs",
        "apply_shape_z_order_pairs_native",
        Exempt::DelegatesTo("write_shape_z_order_pairs"),
        "순위 대입을 위임한다. 대상 검증이 끝난 뒤 대입과 구역 raw_stream 무효화를 함께 수행한다.",
    ),
    (
        "commands/table_ops.rs",
        "set_cell_properties_native",
        Exempt::DelegatesTo("set_cell_properties_at_path_native"),
        "최상위 셀을 Native 경로 편집으로 전달한다. 위임 함수가 구역 원본 스트림을 무효화한다.",
    ),
    (
        "commands/table_ops.rs",
        "set_cell_zone_properties_native",
        Exempt::DelegatesTo("set_cell_zone_properties_at_path_native"),
        "최상위 표의 셀 영역 편집을 Native 경로 함수에 위임한다. 위임 함수가 구역 원본 스트림을 무효화한다.",
    ),
    (
        "queries/memo_query.rs",
        "remove_memo",
        Exempt::DelegatesTo("remove_memo_only"),
        "댓글 자손의 순환을 먼저 검사한 뒤 개별 삭제 helper에 위임한다. helper가 편집 구역의 raw_stream을 비운다.",
    ),
    (
        "commands/compose_controls.rs",
        "insert_ruby_at",
        Exempt::DelegatesTo("insert_compose_control"),
        "입력을 덧말로 만든 뒤 넣기 공통 함수에 위임한다. 공통 함수가 구역의 raw_stream을 비운다.",
    ),
    (
        "commands/compose_controls.rs",
        "insert_char_overlap_at",
        Exempt::DelegatesTo("insert_compose_control"),
        "입력을 글자 겹침으로 만든 뒤 넣기 공통 함수에 위임한다. 공통 함수가 구역의 raw_stream을 비운다.",
    ),
    (
        "commands/compose_controls.rs",
        "set_compose_control_at",
        Exempt::DelegatesTo("after_compose_edit"),
        "컨트롤을 바꾼 뒤 다시 짜기 공통 함수에 위임한다. 공통 함수가 구역의 raw_stream을 비운다.",
    ),
    (
        "commands/compose_controls.rs",
        "insert_ruby_native",
        Exempt::DelegatesTo("insert_ruby_at"),
        "본문 문단 주소로 영역 공통 함수에 위임한다.",
    ),
    (
        "commands/compose_controls.rs",
        "insert_char_overlap_native",
        Exempt::DelegatesTo("insert_char_overlap_at"),
        "본문 문단 주소로 영역 공통 함수에 위임한다.",
    ),
    (
        "commands/compose_controls.rs",
        "set_compose_control_native",
        Exempt::DelegatesTo("set_compose_control_at"),
        "본문 문단 주소로 영역 공통 함수에 위임한다.",
    ),
    (
        "commands/compose_controls.rs",
        "delete_compose_control_native",
        Exempt::DelegatesTo("delete_compose_control_at"),
        "본문 문단 주소로 영역 공통 함수에 위임한다.",
    ),
    (
        "host_font_environment.rs",
        "prepare_declared_font_fallbacks_with",
        Exempt::SessionState,
        "실제 글꼴 공급 관측과 파생 조판 캐시만 갱신한다. issue_8153_scoped_host_font_selection에서 관측 적용 전후 원본 저장 바이트를 대조한다.",
    ),
    (
        "host_font_environment.rs",
        "set_observed_font_fallbacks_native",
        Exempt::SessionState,
        "공급 관측을 검증한 뒤 같은 세션 환경 갱신 경로에 전달한다. issue_8153_scoped_host_font_selection에서 공개 API 적용 전후 원본 저장 바이트를 대조한다.",
    ),
    (
        "native_pua_fonts.rs",
        "prepare_native_otf_fonts_with",
        Exempt::SessionState,
        "실제 OTF 프로그램과 파생 조판 캐시만 갱신한다. native_pua_host_font_protocol에서 공급·해제 전후 문서 IR과 HWP 저장 바이트 보존을 검사한다.",

    ),
    (
        "commands/object_ops/picture.rs",
        "insert_picture_native",
        Exempt::DelegatesTo("insert_picture_native_anchored"),
        "기존 그림 넣기 진입점은 구역 무효화를 수행하는 공통 구현에 위임한다(칸 문단 앵커 여부만 다르다, #8556).",
    ),
    (
        "commands/object_ops/picture.rs",
        "insert_picture_in_cell_native",
        Exempt::DelegatesTo("insert_picture_native_anchored"),
        "칸 경로를 검증한 뒤 같은 공통 구현에 칸 문단 앵커로 위임한다(#8556).",
    ),
    (
        "commands/clipboard.rs",
        "set_paste_before_object",
        Exempt::SessionState,
        "다음 붙이기가 고른 개체 앞에 오는지 세션 표시만 바꾼다. 문서 IR은 붙이기 함수가 바꾼다.",
    ),
    (
        "commands/clipboard.rs",
        "paste_internal_native",
        Exempt::DelegatesTo("paste_internal_at_caret_native"),
        "기존 붙이기 진입점은 구역 무효화를 수행하는 공통 구현에 위임한다.",
    ),
    (
        "commands/clipboard.rs",
        "paste_internal_text_logical_native",
        Exempt::DelegatesTo("paste_internal_at_caret_native"),
        "순수 조각과 논리 위치를 검증한 뒤 구역 무효화 공통 구현에 위임한다.",
    ),
    (
        "commands/clipboard.rs",
        "paste_internal_logical_native",
        Exempt::DelegatesTo("paste_internal_at_caret_native"),
        "논리 캐럿을 조각에 맞는 자리로 바꾼 뒤 캐럿 붙이기 공통 함수에 위임한다. 공통 함수가 raw_stream을 무효화한다.",
    ),
    (
        "commands/html_import.rs",
        "paste_html_native",
        Exempt::DelegatesTo("paste_html_at_caret_native"),
        "기존 HTML 붙이기는 구역 무효화 공통 구현에 위임한다.",
    ),
    (
        "commands/html_import.rs",
        "paste_html_text_logical_native",
        Exempt::DelegatesTo("paste_html_at_caret_native"),
        "순수 HTML을 검증한 뒤 구역 무효화 공통 구현에 위임한다.",
    ),
    (
        "commands/text_editing.rs",
        "delete_range_native",
        Exempt::DelegatesTo("delete_range_with_boundaries"),
        "원문·셀 삭제 경계를 공통 함수로 넘긴다. 공통 함수가 대상 구역의 raw_stream을 비운 뒤 삭제를 적용한다.",
    ),
    (
        "commands/control_codes.rs",
        "insert_title_mark_native",
        Exempt::DelegatesTo("refresh_section_native"),
        "제목 차례 표시를 문단에 넣은 뒤 그 구역을 다시 맞추며, 구역 갱신이 raw_stream을 비운다.",
    ),
    (
        "commands/document.rs",
        "clear_distribution_native",
        Exempt::SurgicalRawEdit,
        "배포용 해제. `convert_to_editable` 과 같은 원본 수술에 더해 배포용 저장 설정 \
         (`doc_info.distribution`·`distribution_save`)만 지운다. 이 설정은 DocInfo 레코드가 \
         아니라 직렬화기가 ViewText·Scripts 를 감쌀 때만 읽는다.",
    ),
    (
        "commands/document.rs",
        "set_distribution_native",
        Exempt::NoPassthrough,
        "배포용 저장 설정(`doc_info.distribution`·`distribution_save`)만 바꾼다. DocInfo 레코드도 \
         본문도 아니며, 직렬화기가 저장할 때 구역·Scripts 스트림을 이 설정으로 감싼다 \
         (`serializer/cfb_writer.rs`). 구역 패스스루 바이트는 감싸기 전 평문으로 그대로 쓰인다.",
    ),
    (
        "commands/formatting.rs",
        "reflow_body_paragraph_range_native",
        Exempt::DelegatesTo("refresh_section_native"),
        "범위 전체를 검증해 줄을 계산한 뒤 구역 패스스루·파생 상태를 갱신한다.",
    ),
    (
        "commands/border_paint_edit.rs",
        "discard_border_paint_undo_native",
        Exempt::SessionState,
        "#7998: history 소유 undo journal만 폐기하며 문서 IR·저장 raw stream을 변경하지 않는다. 복원 시 실제 편집은 별도 commit 경로에서 무효화한다.",
    ),
    (
        "commands/object_ops/shape/text_art.rs",
        "register_text_art_font_native",
        Exempt::SessionState,
        "글맵시를 그릴 글꼴 바이트와 쪽 트리 캐시만 바꾼다. 문서 IR과 저장 raw는 건드리지 않는다.",
    ),
    (
        "native_pua_fonts.rs",
        "prepare_native_pua_fonts_with",
        Exempt::SessionState,
        "공급한 원 PUA 프로그램과 파생 측정·배치 캐시만 교체한다. 문서 IR을 편집하지 않으며 native_pua_host_font_protocol에서 세션 해제 전후 IR·저장 HWP 바이트 보존을 검사한다.",
    ),
    (
        "native_pua_fonts.rs",
        "register_native_pua_font",
        Exempt::SessionState,
        "family/style별 원 PUA 세션 프로그램과 파생 배치만 갱신한다. 저장 문서의 face·문자·raw를 바꾸지 않으며 공통 refresh_native_pua_font_layout 경로를 쓴다.",
    ),
    (
        "native_pua_fonts.rs",
        "register_native_pua_font_for_source",
        Exempt::SessionState,
        "원본 글꼴 유형별 PUA 세션 프로그램과 파생 배치만 갱신하며 문서 IR과 저장 raw는 변경하지 않는다.",
    ),
    (
        "native_pua_fonts.rs",
        "register_literal_figure_space_font",
        Exempt::SessionState,
        "리터럴 공백의 실제 공급 프로그램과 파생 조판 캐시만 갱신한다. native_pua_host_font_protocol에서 등록·해제 전후 명시 exact 소유권·문서 IR·저장 HWP 바이트 보존을 검사한다.",
    ),
    (
        "native_pua_fonts.rs",
        "register_literal_figure_space_font_for_source",
        Exempt::SessionState,
        "원본 글꼴 유형별 공백 세션 메트릭과 파생 배치만 갱신하며 문서 IR과 저장 raw는 변경하지 않는다.",
    ),
    (
        "native_pua_fonts.rs",
        "clear_native_pua_fonts",
        Exempt::SessionState,
        "원 PUA 공급과 파생 캐시만 해제한다. native_pua_host_font_protocol에서 명시 exact 소유권·원본 IR·실제 저장 HWP 바이트 보존을 검사한다.",
    ),
    (
        "commands/document/metafile_fonts.rs",
        "register_metafile_font_native",
        Exempt::SessionState,
        "메타파일 paint의 host font와 파생 cache만 바꾼다. metafile_font_session_contract가 등록·중복 등록·해제·재등록 전후 문서 IR·저장 bytes 보존을 검사한다.",
    ),
    (
        "commands/document/metafile_fonts.rs",
        "clear_metafile_fonts_native",
        Exempt::SessionState,
        "문서 IR을 바꾸지 않고 host font 세대와 paint cache만 해제한다. metafile_font_session_contract가 저장 bytes와 원본 IR 보존을 검사한다.",
    ),
    (
        "commands/document/legacy_font_outlines.rs",
        "clear_text_font_family_native",
        Exempt::SessionState,
        "선택한 family의 paint 전용 글꼴 공급과 coverage만 해제한다. legacy_font_outline_contract에서 해제 전후 원본 IR과 저장 HWP 바이트 보존을 검사한다.",
    ),
    (
        "commands/document/legacy_font_outlines.rs",
        "register_text_font_glyph_coverage_native",
        Exempt::SessionState,
        "원문 IR·raw stream 대신 paint용 pua_coverage 세션만 등록한다. text_font_coverage_registration의 registered_upright_face_resolves_quoted_css_and_keeps_document_source가 공개 등록 전후 HWP/HWPX 바이트 보존을 검사한다.",
    ),
    (
        "commands/document/legacy_font_outlines.rs",
        "register_hft_outline_font_native",
        Exempt::SessionState,
        "#7902: legacy_font_outlines의 paint 전용 프로그램만 등록·교체한다. 문서 IR과 저장 HWP 바이트 보존은 legacy_font_outline_contract의 public API 실행으로 검사한다.",
    ),
    (
        "commands/document/legacy_font_outlines.rs",
        "register_hft_outline_font_candidates_native",
        Exempt::SessionState,
        "실제 후보 순서의 paint 전용 CFF 세션만 원자적으로 등록·교체한다. legacy_font_outline_contract가 공개 단일·분할 API의 저장 IR·HWP 바이트 보존과 오류 시 기존 후보 보존을 검사한다. raw stream을 무효화할 문서 편집은 하지 않는다.",
    ),
    (
        "viewport_layout.rs",
        "set_viewport_editing_page",
        Exempt::SessionState,
        "편집 시 우선 계산할 쪽 수를 ViewportLayout.demand에 기록한다.",
    ),
    (
        "viewport_layout.rs",
        "advance_viewport_layout",
        Exempt::SessionState,
        "저장된 문단·필드를 읽어 조판 커서와 공개 쪽을 갱신한다. 번호 마커와 현재·전체 쪽 표시값은 조판 파생값이며 원본 필드·구역 스트림을 보존한다.",
    ),
    (
        "viewport_layout.rs",
        "finish_viewport_layout",
        Exempt::SessionState,
        "남은 조판을 advance_viewport_layout으로 완료한다. 저장할 문단·컨트롤과 DocInfo를 보존한다.",
    ),
    (
        "font_environment.rs",
        "set_font_environment",
        Exempt::SessionState,
        "#6389: 명시적 폰트 환경과 파생 조판·측정 캐시만 교체한다. issue_6389_environment_changes_measurement_and_paint_without_editing_document에서 적용·해제 전후 저장 bytes와 원본 face 보존을 검사한다.",
    ),
    // #7084 렌더 세션 API는 직렬화된 문서 상태를 변경하지 않는다.
    // issue_7084_canvas_metric_session은 원본 HWP/HWPX IR과 이동 가능한 SVG 보존을 검사한다.
    (
        "canvas_metric_requests.rs",
        "collect_canvas_metric_requests",
        Exempt::SessionState,
        "#7084: 원문에서 측정 요청을 읽고 세션의 pending ticket만 갱신한다. 원문 IR 보존은 collected_original_requests_register_and_preserve_ir_and_portable_svg에서 검사한다.",
    ),
    (
        "canvas_metric_requests.rs",
        "register_canvas_metric_replies",
        Exempt::SessionState,
        "#7084: 요청 세대·descriptor 검증 후 렌더 전용 측정 snapshot을 등록한다. 원문·원본 스트림은 변경하지 않으며 실패 원자성과 정상 IR 보존을 issue_7084_canvas_metric_session에서 검사한다.",
    ),
    (
        "canvas_metrics.rs",
        "begin_canvas_metric_session",
        Exempt::SessionState,
        "#7084: 문서/폰트/backend 세대의 측정 소유자와 파생 조판 상태만 교체한다. canvas_session_switch_rebuilds_positions_and_protects_portable_output에서 IR 무변경을 검사한다.",
    ),
    (
        "canvas_metrics.rs",
        "register_canvas_metrics",
        Exempt::SessionState,
        "#7084: 보충 진행폭 store와 파생 조판만 갱신한다. canvas_session_switch_rebuilds_positions_and_protects_portable_output에서 IR·portable 출력 보존을 검사한다.",
    ),
    (
        "canvas_metrics.rs",
        "select_canvas_metrics",
        Exempt::SessionState,
        "#7084: Canvas/portable 렌더 문맥만 전환하고 저장 원본은 보존한다. collected_original_requests_register_and_preserve_ir_and_portable_svg에서 전환 전후를 대조한다.",
    ),
    (
        "hyperlink.rs",
        "insert_hyperlink_native",
        Exempt::DelegatesTo("insert_hyperlink_command"),
        "웹 주소 Command를 공통 삽입 경로에 넘긴다. 그 경로가 commit helper로 구역 raw_stream과 페이지 캐시를 무효화한다 (#6963).",
    ),
    (
        "hyperlink.rs",
        "insert_bookmark_hyperlink_native",
        Exempt::DelegatesTo("insert_hyperlink_command"),
        "책갈피 Command를 공통 삽입 경로에 넘긴다. 그 경로가 commit helper로 구역 raw_stream과 페이지 캐시를 무효화한다 (#6963).",
    ),
    (
        "hyperlink.rs",
        "update_hyperlink_native",
        Exempt::DelegatesTo("update_hyperlink_command"),
        "주소가 바뀐 경우에만 공통 수정 경로가 commit helper로 적용한다. helper가 구역 raw_stream을 무효화하며 동일 주소는 무변경이다 (#6963).",
    ),
    (
        "hyperlink.rs",
        "update_bookmark_hyperlink_native",
        Exempt::DelegatesTo("update_hyperlink_command"),
        "대상 책갈피가 바뀐 경우에만 공통 수정 경로가 commit helper로 적용한다. 동일 대상은 무변경이다 (#6963).",
    ),
    (
        "hyperlink.rs",
        "replace_hyperlink_text_native",
        Exempt::DelegatesTo("commit_hyperlink_paragraph"),
        "표시 문자열 교체 후보의 raw_stream 및 페이지 무효화를 공통 commit helper에 위임한다 (#6963).",
    ),
    (
        "hyperlink.rs",
        "mark_hyperlink_as_proof_native",
        Exempt::DelegatesTo("commit_hyperlink_paragraph"),
        "방금 건 하이퍼링크를 교정 부호 자료 연결로 바꾼 후보를 공통 commit helper로 적용한다. helper가 구역 raw_stream과 페이지 캐시를 무효화한다.",
    ),
    (
        "hyperlink.rs",
        "remove_hyperlink_native",
        Exempt::DelegatesTo("remove_hyperlink_with_format_native"),
        "서식 복원 없이 필드만 제거하는 호환 래퍼. 복원 옵션을 받는 제거 경로와 공통 commit helper를 거쳐 무효화한다 (#6963).",
    ),
    (
        "hyperlink.rs",
        "remove_hyperlink_with_format_native",
        Exempt::DelegatesTo("commit_hyperlink_paragraph"),
        "표시 글자를 보존한 제거 후보를 공통 commit helper로 적용한다. helper가 구역 raw_stream과 페이지 캐시를 무효화한다 (#6963).",
    ),
    (
        "commands/paragraph_block/import_json.rs",
        "import_paragraph_block_json_native",
        Exempt::DelegatesTo("import_paragraph_block_native"),
        "#3587: JSON 어댑터의 dry-run은 무변경, 실행은 native 가져오기의 DocInfo/구역 무효화 경로에 위임한다. issue_3587_template_operation과 실제 WASM import-wasm-contract에서 실패 무변경 및 저장 재열기를 검사한다.",
    ),
    (
        "commands/paragraph_block/import.rs",
        "import_paragraph_block_native",
        Exempt::DelegatesTo("commit_block_content"),
        "#3587: 자원 준비 후 Resources::commit은 DocInfo를 dirty로 표시하고, 공통 commit_block_content가 삽입한 구역 raw_stream을 무효화한다. 실패 무변경 및 HWP/HWPX 재열기는 issue_3587_block_import에서 검사한다.",
    ),
    (
        "commands/document.rs",
        "begin_group_snapshot_native",
        Exempt::SessionState,
        "묶음 편집의 되돌리기 스냅샷만 잡는다. 문서 IR 무변경.",
    ),
    (
        "commands/document.rs",
        "commit_group_snapshot_native",
        Exempt::SessionState,
        "잡아 둔 묶음 스냅샷을 이력에 넣을 뿐이다. 문서 IR 무변경.",
    ),
    (
        "commands/paragraph_block/import.rs",
        "import_master_pages_native",
        Exempt::DelegatesTo("import_master_pages_from_section"),
        "바탕쪽을 가진 첫 원본 구역을 찾아 공통 바탕쪽 가져오기에 맡긴다. 그 함수가 대상 구역의 패스스루를 무효화한다.",
    ),
    (
        "commands/tracked_review.rs",
        "propose_text_change",
        Exempt::DelegatesTo("record_text_edit"),
        "변경 제안을 공통 변경 기록 함수에 맡긴다. 그 함수가 고친 구역의 패스스루를 무효화한다.",
    ),
    (
        "queries/field_query.rs",
        "repair_bookmark_reference",
        Exempt::DelegatesTo("edit_text_at_path"),
        "책갈피 참조를 고치면 edit_text_at_path가 reflow_field_path_paragraph를 통해 해당 구역의 raw_stream을 비운다.",
    ),
    (
        "queries/field_query.rs",
        "convert_letters_at_path",
        Exempt::DelegatesTo("edit_text_at_path"),
        "글자 변환을 경로 문단 공통 편집에 맡긴다. 그 함수가 고친 구역의 패스스루를 무효화한다.",
    ),
    (
        "queries/field_query.rs",
        "mask_text_at_path",
        Exempt::DelegatesTo("edit_text_at_path"),
        "개인정보 가리기를 경로 문단 공통 편집에 맡긴다. 그 함수가 고친 구역의 패스스루를 무효화한다.",
    ),
    (
        "commands/paragraph_block/repeat.rs",
        "repeat_paragraph_block_native",
        Exempt::DelegatesTo("repeat_paragraph_block_prepared"),
        "#3587: 준비 후 commit_paragraph_block이 삽입과 대상 구역 raw_stream 무효화를 함께 수행한다.",
    ),
    (
        "commands/paragraph_block/template.rs",
        "repeat_and_fill_paragraph_block_native",
        Exempt::DelegatesTo("commit_paragraph_block"),
        "#3587: detached 채우기 준비 후 공통 commit에서 삽입·구역 원본 스트림 무효화를 수행한다.",
    ),
    (
        "commands/paragraph_block/template_operation.rs",
        "apply_template_operation_json_native",
        Exempt::DelegatesTo("execute_template_operation_native"),
        "#3587: dry-run은 무변경 조회, 실제 실행은 typed 연산 디스패처로 위임한다.",
    ),
    (
        "commands/paragraph_block/template_operation.rs",
        "execute_template_operation_native",
        Exempt::DelegatesTo("repeat_and_fill_paragraph_block_native"),
        "#3587: 문단 복제는 공통 commit, 나머지 분기는 fill_template_native·repeat_and_fill_table_rows_native가 직접 구역 원본 스트림을 무효화한다. 세 경로의 저장·재열기는 issue_3587_template_plan 및 template_operation에서 검증한다.",
    ),
    (
        "commands/object_ops/table.rs",
        "delete_cell_picture_control_by_path_native",
        Exempt::DelegatesTo("delete_cell_control_by_path_native"),
        "그림 종류를 지정하는 래퍼. 공통 helper가 삭제와 구역 raw_stream 무효화를 수행한다.",
    ),
    (
        "commands/object_ops/table.rs",
        "delete_cell_shape_control_by_path_native",
        Exempt::DelegatesTo("delete_cell_control_by_path_native"),
        "#7375: 도형 종류를 검증하는 래퍼. 공통 helper가 해당 셀 컨트롤 삭제와 구역 raw_stream 무효화를 수행한다. issue_7375_cell_shape_move_transform에서 HWP/HWPX 저장·재열기 뒤 삭제가 유지되는지 검증한다.",
    ),
    (
        "commands/object_ops/table.rs",
        "delete_cell_table_control_by_path_native",
        Exempt::DelegatesTo("delete_cell_control_by_path_native"),
        "표 종류를 지정하는 래퍼. 공통 helper가 삭제와 구역 raw_stream 무효화를 수행한다.",
    ),
    (
        "commands/object_ops/table.rs",
        "set_cell_shape_properties_by_path_native",
        Exempt::DelegatesTo("finish_loaded_source_cache_after_object_edit"),
        "#7375: 공통 helper가 변경된 모델의 원본 캐시를 무효화하고, 모델·DocInfo·저장 프레임이 모두 원본과 같아졌을 때만 봉인한 캐시를 복원한다. issue_7375_cell_shape_move_transform에서 이동·곡률 저장과 다른 편집 보존, 원래 표시 경계의 복원을 검증한다.",
    ),
    // ── 세션/캐시 상태만 변경 (문서 IR 비변경) ──────────────────────────────
    (
        "mod.rs",
        "set_header_footer_edit_page_native",
        Exempt::SessionState,
        "편집 중인 쪽 번호만 바꾼다. 문서 원본과 조판 결과는 바꾸지 않는다.",
    ),
    (
        "mod.rs",
        "set_dpi",
        Exempt::SessionState,
        "렌더 DPI·해소 스타일·페이지네이션만 갱신. 문서 IR 무변경.",
    ),
    (
        "mod.rs",
        "set_hangul2024_compat",
        Exempt::SessionState,
        "[#5524] 세션 호환 모드 플래그·재페이지네이션만 갱신. 문서 IR 무변경.",
    ),
    (
        "mod.rs",
        "set_print_bmp_full_color",
        Exempt::SessionState,
        "Print의 BMP 색상 처리 옵션을 설정하고 출력 캐시를 비운다. 문서 IR과 원본 저장 스트림은 유지한다.",
    ),
    (
        "mod.rs",
        "set_print_png_rgb555",
        Exempt::SessionState,
        "현재 세션의 Print 이미지 색상 옵션을 설정하고 출력 캐시만 비운다. 저장 문서의 IR과 원본 스트림은 유지한다.",
    ),
    (
        "mod.rs",
        "set_print_png_full_color",
        Exempt::SessionState,
        "인쇄용 PNG의 색상 정책과 출력 캐시만 갱신한다. 저장 문서의 IR과 원본 스트림은 유지한다.",
    ),
    (
        "mod.rs",
        "set_print_job_context",
        Exempt::SessionState,
        "인쇄 작업의 파일명·현지 시각과 출력 레이어 캐시만 갱신한다. 원본 DocInfo와 본문 스트림은 유지한다.",
    ),
    (
        "queries/rendering.rs",
        "begin_deferred_pagination",
        Exempt::SessionState,
        "편집이 만든 descriptor로 shadow pagination job과 측정 캐시만 준비. 문서 IR 무변경.",
    ),
    (
        "queries/rendering.rs",
        "step_deferred_pagination",
        Exempt::SessionState,
        "shadow 결과를 pagination·측정·dirty 캐시에 commit. `Table::dirty`는 직렬화 비대상 런타임 플래그.",
    ),
    (
        "queries/rendering.rs",
        "cancel_deferred_pagination",
        Exempt::SessionState,
        "pending shadow job만 폐기. 문서 IR과 패스스루 무변경.",
    ),
    (
        "queries/rendering.rs",
        "flush_deferred_pagination",
        Exempt::SessionState,
        "pending job을 drain하거나 기존 paginate로 fallback. 편집 IR은 선행 뮤테이터가 이미 무효화.",
    ),
    (
        "queries/rendering.rs",
        "repaginate_if_needed",
        Exempt::SessionState,
        "dirty 구역을 다시 쪽으로 나눌 뿐(pagination·측정 캐시). 문서 IR 무변경 — \
         선행 편집 뮤테이터가 이미 무효화했다.",
    ),
    (
        "queries/document_info.rs",
        "update_document_summary",
        Exempt::SurgicalRawEdit,
        "문서 요약은 구역·DocInfo 밖 저장 자리다. HWP 요약 스트림(extra_streams)과 HWPX content.hpf metadata 원문을 직접 고쳐 쓴다.",
    ),
    (
        "queries/document_info.rs",
        "restore_document_summary",
        Exempt::SurgicalRawEdit,
        "update_document_summary가 고친 요약 원문(HWP 요약 스트림, HWPX content.hpf)을 처음 바이트로 되돌린다. 구역·DocInfo 패스스루와 무관하다.",
    ),
    (
        "queries/document_info.rs",
        "set_document_summary_json",
        Exempt::SurgicalRawEdit,
        "JSON 을 풀어 update_document_summary 로 요약 원문만 고쳐 쓴다. 구역·DocInfo 패스스루와 무관하다.",
    ),
    (
        "queries/memo_query.rs",
        "insert_memo_at",
        Exempt::DelegatesTo("insert_memo_at_checked"),
        "겹치는 메모를 막는 insertMemo 경로로 insert_memo_at_checked에 넘긴다. 구역 raw_stream 무효화는 그 함수가 한다.",
    ),
    (
        "queries/memo_query.rs",
        "insert_memo_by_path",
        Exempt::DelegatesTo("insert_memo_by_path_checked"),
        "겹치는 메모를 막는 insertMemoByPath 경로로 insert_memo_by_path_checked에 넘긴다. 구역 raw_stream 무효화는 그 함수가 한다.",
    ),
    (
        "queries/memo_query.rs",
        "insert_memo_reply_json_native",
        Exempt::DelegatesTo("insert_memo_at_checked"),
        "댓글을 부모와 같은 자리에 insert_memo_at_checked(표 칸이면 insert_memo_by_path_checked)로 단다. 두 함수 모두 구역 raw_stream을 무효화한다.",
    ),
    (
        "queries/memo_query.rs",
        "insert_memo_json_native",
        Exempt::DelegatesTo("insert_memo_at"),
        "insertMemo의 {author,text} JSON을 읽은 뒤 insert_memo_at에 넘긴다. 구역 raw_stream 무효화는 insert_memo_at이 한다 (#8017).",
    ),
    (
        "queries/memo_query.rs",
        "insert_memo_by_path_json_native",
        Exempt::DelegatesTo("insert_memo_by_path"),
        "insertMemoByPath의 셀 경로와 JSON을 읽은 뒤 insert_memo_by_path에 넘긴다. 구역 raw_stream 무효화는 insert_memo_by_path가 한다 (#8017).",
    ),
    (
        "queries/changed_pages.rs",
        "pages_covering_paragraphs",
        Exempt::SessionState,
        "조판 커버리지를 읽어 페이지 번호만 돌려주는 조회. `&mut` 는 paginate_if_needed \
         한 줄 때문이며 문서 IR 무변경 — 편집 IR은 선행 뮤테이터가 이미 무효화.",
    ),
    (
        "commands/clipboard.rs",
        "clear_clipboard_native",
        Exempt::SessionState,
        "`self.clipboard = None` 뿐.",
    ),
    (
        "commands/clipboard.rs",
        "copy_selection_native",
        Exempt::SessionState,
        "복사 — 읽기 후 `self.clipboard` 에만 기록.",
    ),
    (
        "commands/clipboard.rs",
        "copy_selection_logical_native",
        Exempt::SessionState,
        "[#7444] 논리 오프셋 복사 — 읽기 후 `self.clipboard` 에만 기록.",
    ),
    (
        "commands/clipboard.rs",
        "copy_selection_for_table_native",
        Exempt::SessionState,
        "표로 옮길 문단을 복제해 `store_clipboard`로 `self.clipboard`에만 기록한다.",
    ),
    (
        "commands/clipboard.rs",
        "copy_selection_in_cell_native",
        Exempt::SessionState,
        "복사 — 읽기 후 `self.clipboard` 에만 기록.",
    ),
    (
        "commands/clipboard.rs",
        "copy_selection_in_cell_by_path_native",
        Exempt::SessionState,
        "경로 기반 복사 — 읽기 후 `self.clipboard` 에만 기록.",
    ),
    (
        "commands/clipboard.rs",
        "copy_selection_in_cell_by_path_logical_native",
        Exempt::SessionState,
        "경로 기반 논리 범위 복사 — 읽기 후 `self.clipboard` 에만 기록.",
    ),
    (
        "commands/clipboard.rs",
        "paste_internal_in_cell_by_path_native",
        Exempt::DelegatesTo("paste_internal_in_cell_by_path_at"),
        "글자 캐럿으로 셀 붙이기 공통 함수에 위임한다. 공통 함수가 구역의 raw_stream을 비운다.",
    ),
    (
        "commands/clipboard.rs",
        "paste_internal_in_cell_by_path_logical_native",
        Exempt::DelegatesTo("paste_internal_in_cell_by_path_at"),
        "논리 캐럿으로 셀 붙이기 공통 함수에 위임한다. 공통 함수가 구역의 raw_stream을 비운다.",
    ),
    (
        "commands/html_import.rs",
        "paste_html_in_cell_by_path_native",
        Exempt::DelegatesTo("paste_html_in_cell_by_path_at"),
        "글자 캐럿으로 셀 HTML 붙이기 공통 함수에 위임한다. 공통 함수가 구역의 raw_stream을 비운다.",
    ),
    (
        "commands/html_import.rs",
        "paste_html_in_cell_by_path_logical_native",
        Exempt::DelegatesTo("paste_html_in_cell_by_path_at"),
        "논리 캐럿으로 셀 HTML 붙이기 공통 함수에 위임한다. 공통 함수가 구역의 raw_stream을 비운다.",
    ),
    (
        "commands/formatting_runs.rs",
        "get_char_shape_runs_in_cell_by_path_native",
        Exempt::SessionState,
        "[#6788] 구간 검증과 모양 목록 직렬화만 하는 순수 조회. `&mut` 는 가변 셀 접근자 재사용 때문이며 문서 IR 비변경.",
    ),
    (
        "commands/header_footer_ops.rs",
        "copy_selection_in_header_footer_native",
        Exempt::SessionState,
        "머리말/꼬리말 복사 — 읽기 후 `self.clipboard` 에만 기록. 문서 IR 비변경.",
    ),
    (
        "commands/clipboard.rs",
        "copy_control_native",
        Exempt::SessionState,
        "복사 — `self.clipboard` / `self.paste_cascade_count` 만 변경.",
    ),
    (
        "commands/document.rs",
        "begin_batch_native",
        Exempt::SessionState,
        "`batch_mode` 플래그와 이벤트 로그만 조작.",
    ),
    (
        "commands/document.rs",
        "end_batch_native",
        Exempt::SessionState,
        "`batch_mode` 해제 + 재페이지네이션 + 이벤트 로그 직렬화.",
    ),
    (
        "commands/document.rs",
        "register_exact_font_source_native",
        Exempt::SessionState,
        "[#4968] exact font source registry·kerning measurement context·layout caches만 갱신. 문서 IR·직렬화 대상 무변경.",
    ),
    (
        "commands/document.rs",
        "set_exact_font_instance_native",
        Exempt::SessionState,
        "[#4969] exact slot의 variable-font instance request와 조판 caches만 갱신. 문서 IR·직렬화 대상 무변경.",
    ),
    (
        "commands/document.rs",
        "clear_exact_font_instance_native",
        Exempt::SessionState,
        "[#4969] exact slot의 instance request를 제거하고 조판 caches만 무효화. 문서 IR·직렬화 대상 무변경.",
    ),
    (
        "commands/document.rs",
        "save_snapshot_native",
        Exempt::SessionState,
        "문서를 clone 해 `snapshot_store` 에 적재. 원본 IR 무변경.",
    ),
    (
        "commands/document.rs",
        "discard_snapshot_native",
        Exempt::SessionState,
        "`snapshot_store` 에서 항목 제거.",
    ),
    (
        "commands/delete_fragment.rs",
        "capture_delete_range_native",
        Exempt::SessionState,
        "[#5769] 삭제 직전 문단 범위를 `fragment_store` 에 적재. 원본 IR 을 읽기만 하고 바꾸지 않는다.",
    ),
    (
        "commands/delete_fragment.rs",
        "discard_delete_fragment_native",
        Exempt::SessionState,
        "[#5769] `fragment_store` 에서 조각 제거. 문서 IR 비변경.",
    ),
    (
        "commands/section_raw_journal.rs",
        "capture_section_raw_native",
        Exempt::SessionState,
        "[#5769] 속성 변경 직전 구역 raw+봉인을 저널에 적재. IR 비변경(읽기 전용).",
    ),
    (
        "commands/section_raw_journal.rs",
        "discard_section_raw_native",
        Exempt::SessionState,
        "[#5769] 구역 raw 저널에서 항목 제거. 문서 IR 비변경.",
    ),
    (
        "commands/picture_transform_journal.rs",
        "capture_picture_transform_native",
        Exempt::SessionState,
        "[#6806] 그림 common/shape 변환 상태를 복제해 Undo 저널과 ID만 갱신. 원본 문서 IR·구역 raw는 읽기만 한다.",
    ),
    (
        "commands/picture_transform_journal.rs",
        "discard_picture_transform_native",
        Exempt::SessionState,
        "[#6806] 그림 변환 Undo 저널에서 handle만 제거. 문서 IR·구역 raw는 변경하지 않는다.",
    ),
    (
        "commands/formatting.rs",
        "get_cell_char_properties_at_by_path",
        Exempt::SessionState,
        "순수 조회. `&mut` 는 가변 접근자(`get_cell_paragraph_mut_by_path`) 재사용 때문.",
    ),
    (
        "commands/header_footer_ops.rs",
        "toggle_hide_header_footer_native",
        Exempt::SessionState,
        "세션 집합 `hidden_header_footer` + 렌더 트리 캐시만 변경. 직렬화 비대상.",
    ),
    (
        "commands/table_ops.rs",
        "copy_table_cells_transposed_native",
        Exempt::SessionState,
        "복사 — `table_transpose_clipboard` 에만 기록.",
    ),
    (
        "commands/table_ops.rs",
        "swap_table_transpose_clipboard_native",
        Exempt::SessionState,
        "행/열 바꿈 버퍼 두 자리를 맞바꿀 뿐 문서 IR·저장 raw stream을 바꾸지 않는다.",
    ),
    (
        "queries/field_query.rs",
        "set_active_field",
        Exempt::SessionState,
        "편집 세션의 활성 필드 포커스 + 렌더 캐시 무효화. 직렬화 비대상.",
    ),
    (
        "queries/field_query.rs",
        "set_active_field_in_cell",
        Exempt::SessionState,
        "편집 세션의 활성 필드 포커스. 직렬화 비대상.",
    ),
    (
        "queries/field_query.rs",
        "set_active_field_by_path",
        Exempt::SessionState,
        "편집 세션의 활성 필드 포커스. 직렬화 비대상.",
    ),
    (
        "queries/bookmark_query.rs",
        "set_active_field_at",
        Exempt::SessionState,
        "주소의 컨트롤 번호로 고른 활성 필드 포커스 + 렌더 캐시 무효화. 직렬화 비대상.",
    ),
    (
        "queries/field_query.rs",
        "clear_active_field",
        Exempt::SessionState,
        "활성 필드 해제 + 렌더 캐시 무효화. 직렬화 비대상.",
    ),
    // ── 문서 전체 교체·생성 ────────────────────────────────────────────────
    (
        "commands/document.rs",
        "load_bytes",
        Exempt::WholeDocument,
        "[#8745] 인증·파싱 성공 뒤 Core 전체를 교체한다. 새 문서의 raw_stream·raw_provenance도 \
         함께 설정하며 실패 시 기존 문서와 패스스루 상태를 유지한다.",
    ),
    (
        "commands/document.rs",
        "create_blank_document_native",
        Exempt::WholeDocument,
        "내장 템플릿을 파싱해 `self.document` 를 통째로 교체. 패스스루도 함께 새로 설정된다.",
    ),
    (
        "commands/document.rs",
        "set_document",
        Exempt::WholeDocument,
        "주입된 `Document` 로 통째 교체. 패스스루는 주입 측 IR 의 것을 그대로 따른다.",
    ),
    (
        "commands/document.rs",
        "restore_snapshot_native",
        Exempt::WholeDocument,
        "스냅샷 문서로 통째 복원. 스냅샷은 저장 시점의 패스스루 상태를 그대로 담고 있다.",
    ),
    (
        "commands/delete_fragment.rs",
        "restore_delete_fragment_native",
        Exempt::WholeDocument,
        "[#5769] 조각 복원 — 캡처 시점의 section raw_stream·raw_provenance·캐럿(DocProperties)을 \
         통째로 되돌린다. 스냅샷 복원과 같은 원리로, 복원 뒤 패스스루는 되돌려진 IR 과 다시 일치한다.",
    ),
    (
        "commands/section_raw_journal.rs",
        "restore_section_raw_native",
        Exempt::WholeDocument,
        "[#5769] 구역 raw 복원 — 캡처 시점의 raw_stream·봉인을 되돌려 passthrough 와 IR 을 \
         다시 일치시킨다. 문단 등 IR 은 건드리지 않는다(속성 복원은 setter 호출부 몫).",
    ),
    // ── 무효화 대신 원본 스트림 직접 수술 ──────────────────────────────────
    (
        "commands/document.rs",
        "convert_to_editable_native",
        Exempt::SurgicalRawEdit,
        "`Document::convert_to_editable` 이 `header.raw_data = None` + \
         `distribute_doc_data_removed` 를 세우고, 직렬화기가 원본 스트림에서 \
         DISTRIBUTE_DOC_DATA 만 surgical remove 한다(`serializer/doc_info.rs:27-30`).",
    ),
    (
        "commands/formatting.rs",
        "find_or_create_font_id_native",
        Exempt::SurgicalRawEdit,
        "DocInfo 를 dirty 로 만드는 대신 `surgical_insert_font_all_langs` 로 원본 \
         스트림에 FACE_NAME 을 직접 삽입한다(전체 재직렬화 회피 — FIX-4 계열 위험).",
    ),
    (
        "commands/formatting.rs",
        "find_or_create_font_id_for_lang",
        Exempt::SurgicalRawEdit,
        "위와 동일 — `surgical_insert_font_all_langs` 로 원본 스트림 직접 반영.",
    ),
    // ── 패스스루 부재 ──────────────────────────────────────────────────────
    (
        "commands/document.rs",
        "populate_external_images_from_dir",
        Exempt::NoPassthrough,
        "HWP3 외부 경로 그림 전용(비-wasm CLI 경로). HWP3 파서는 \
         `raw_stream: None`(`parser/hwp3/mod.rs:3241`)이라 무효화할 패스스루가 없고, \
         적재 대상 `bin_data_content` 는 DocInfo 레코드가 아니라 BinData 저장소다.",
    ),
    (
        "commands/object_ops/chart.rs",
        "set_chart_data_native",
        Exempt::NoPassthrough,
        "[#4100] 차트 값 편집. 바꾸는 것은 `bin_data_content` 슬롯 바이트뿐이고 그것은 \
         BodyText·DocInfo 스트림이 아니라 **BinData 저장소**라 패스스루 대상이 아니다 \
         (`serializer/cfb_writer.rs`가 IR 에서 매번 재방출, HWPX 는 \
         `serializer/hwpx/mod.rs`가 `Chart/chartN.xml` 로 무가공 방출). 문단·컨트롤·\
         DocInfo 레코드는 건드리지 않는다. 근거는 말이 아니라 판정으로 둔다 — \
         `tests/issue_4100_chart_data_edit.rs::the_edit_survives_hwp5_save_despite_stream_passthrough` \
         가 HWP5 저장→재파스에서 편집 생존을 확인한다.",
    ),
    (
        "commands/object_ops/chart.rs",
        "set_chart_data_by_index_native",
        Exempt::NoPassthrough,
        "[#4100] 위와 같다 — 문서 순번으로 지목하는 정본 주소 경로이고 기록 대상은 동일한 \
         `bin_data_content` 슬롯이다.",
    ),
    // ── 호출자 책임 ────────────────────────────────────────────────────────
    (
        "commands/document.rs",
        "document_mut",
        Exempt::CallerResponsibility,
        "`&mut Document` 를 그대로 넘기는 탈출구. 스스로는 아무것도 바꾸지 않으므로 \
         무효화 책임은 전적으로 호출자에게 있다.",
    ),
    // ── 위임 ───────────────────────────────────────────────────────────────
    (
        "commands/object_ops/table.rs",
        "create_table_native",
        Exempt::DelegatesTo("create_table_with_options_native"),
        "[#5819] 기본 옵션을 전달하는 래퍼. 공통 표 생성 함수가 구역 raw_stream을 무효화한다.",
    ),
    (
        "commands/table_ops.rs",
        "paste_table_cells_transposed_as_new_table_native",
        Exempt::DelegatesTo("create_table_native"),
        "표 생성 경로를 그대로 태운다.",
    ),
    (
        "commands/table_ops.rs",
        "fit_table_to_page_native",
        Exempt::DelegatesTo("set_table_column_widths_native"),
        "열 폭 계산만 하고 실제 반영은 열 폭 설정 뮤테이터가 한다.",
    ),
    (
        "commands/table_ops.rs",
        "evaluate_table_formula",
        Exempt::DelegatesTo("replace_text_in_cell_native_impl"),
        "[#4135] 계산만 할 때는 IR 비변경. 결과 기록은 일반 셀 텍스트 치환 경로에 위임하며 \
         그 경로가 section raw passthrough를 무효화한다.",
    ),
    (
        "commands/table_ops.rs",
        "remove_border_fill_tails_native",
        Exempt::CallerResponsibility,
        "[#5959] doc_info.border_fills 의 고아 꼬리 절단 + dirty 플래그 원복만 한다 — \
         섹션 본문 IR 무변경이며 passthrough 무효화·복원은 호출자(TS undo 의 \
         applyIds → restoreSectionRaw 3단)가 담당한다.",
    ),
    (
        "commands/text_editing.rs",
        "insert_text_native",
        Exempt::DelegatesTo("insert_text_at_caret_native"),
        "[#7444] 얇은 래퍼 — 개체 뒤 여부만 false 로 넘기고 삽입·무효화는 위임 대상이 한다.",
    ),
    (
        "commands/text_editing.rs",
        "replace_body_text_local_native",
        Exempt::DelegatesTo("replace_body_text_local"),
        "본문 치환과 구역 raw_stream 무효화는 replace_body_text_local이 수행하고, 이 함수는 편집 결과를 JSON으로 반환한다.",
    ),
    (
        "commands/text_editing.rs",
        "delete_text_native",
        Exempt::DelegatesTo("apply_body_text_edit"),
        "[#7866] 본문 글자 편집의 공통 꼬리(그림 밴드 분기·raw_stream 무효화·재조판·캐럿)를 \
         `apply_body_text_edit` 로 추출했다. 이 함수는 삭제 클로저와 이벤트만 더한다.",
    ),
    (
        "commands/text_editing.rs",
        "replace_text_inheriting_char_shapes_native",
        Exempt::DelegatesTo("apply_body_text_edit"),
        "[#7866] 지운 글자의 모양을 잇는 한 단계 바꾸기 — 무효화·재조판은 `delete_text_native` \
         와 같은 `apply_body_text_edit` 가 수행한다. issue_7866_replace_inherits_char_shapes 가 \
         저장·재열기 뒤 모양 보존을 검사한다.",
    ),
    (
        "commands/text_editing.rs",
        "insert_text_in_cell_native",
        Exempt::DelegatesTo("replace_text_in_cell_native_impl"),
        "얇은 래퍼 — 실제 삽입·무효화는 `_impl` 이 수행.",
    ),
    (
        "commands/page_extract.rs",
        "extract_page_range",
        Exempt::DelegatesTo("delete_paragraph_native"),
        "[#3565] 지우는 일은 전부 문단 삭제 뮤테이터에 위임하고, 그쪽이 손댄 구역의 \
         `raw_stream` 을 무효화한다. 한 문단도 지우지 않은 구역은 원본이 그대로 \
         유효하므로 통과를 남기는 것이 맞다.",
    ),
    (
        "commands/text_editing.rs",
        "insert_text_in_cell_native_deferred_pagination",
        Exempt::DelegatesTo("replace_text_in_cell_native_impl"),
        "페이지네이션 지연 플래그만 다른 래퍼 — 본체는 `_impl`.",
    ),
    (
        "commands/text_editing.rs",
        "replace_text_in_cell_native_deferred_pagination",
        Exempt::DelegatesTo("replace_text_in_cell_native_impl"),
        "원자 치환 래퍼 — 실제 치환·무효화는 `_impl` 이 수행.",
    ),
    (
        "commands/text_editing.rs",
        "delete_text_in_cell_native",
        Exempt::DelegatesTo("delete_text_in_cell_native_impl"),
        "얇은 래퍼 — 실제 삭제·무효화는 `_impl` 이 수행.",
    ),
    (
        "commands/text_editing.rs",
        "delete_text_in_cell_native_deferred_pagination",
        Exempt::DelegatesTo("delete_text_in_cell_native_impl"),
        "페이지네이션 지연 플래그만 다른 래퍼 — 본체는 `_impl`.",
    ),
    (
        "queries/field_query.rs",
        "set_field_value_by_name",
        Exempt::DelegatesTo("set_field_value_by_name_at"),
        "첫 occurrence를 선택하는 호환 래퍼. 실제 필드 치환·section raw_stream 무효화는 occurrence 경로가 수행.",
    ),
    (
        "queries/rendering.rs",
        "set_section_def_native",
        Exempt::DelegatesTo("apply_section_def_json"),
        "JSON 파싱·적용은 공통 헬퍼가 담당.",
    ),
    (
        "queries/rendering.rs",
        "set_section_def_all_native",
        Exempt::DelegatesTo("apply_section_def_json"),
        "전 구역 루프 — 구역별 적용·무효화는 공통 헬퍼가 담당.",
    ),
    (
        "queries/search_query.rs",
        "replace_text_native",
        Exempt::DelegatesTo("delete_text_native"),
        "삭제 + 삽입 조합. 두 뮤테이터가 각각 무효화한다.",
    ),
    (
        "queries/search_query.rs",
        "replace_one_native",
        Exempt::DelegatesTo("delete_text_native"),
        "검색 후 삭제 + 삽입 조합. 두 뮤테이터가 각각 무효화한다.",
    ),
    (
        "queries/search_query.rs",
        "replace_all_native",
        Exempt::DelegatesTo("replace_matches_native"),
        "[#3395] 전량 치환 몸통이 공통 헬퍼로 이관됨. 무효화(`raw_stream = None`)는 헬퍼가 수행.",
    ),
    (
        "queries/search_query.rs",
        "replace_nth_native",
        Exempt::DelegatesTo("replace_matches_native"),
        "[#3395] k번째 매치 치환 — replace_all_native 와 같은 공통 헬퍼에 위임. 무효화는 헬퍼가 수행.",
    ),
    (
        "queries/field_query.rs",
        "insert_click_here_field_at_cursor",
        Exempt::DelegatesTo("insert_click_here_field_at"),
        "웹한글컨트롤 커서 좌표(list/para/pos)를 구역·문단·글자 번호로 옮겨 넘길 뿐이다. \
         삽입과 무효화는 본문 경로(`insert_click_here_field_at`)와 셀 경로 \
         (`insert_click_here_field_at_by_path`)가 한다.",
    ),
    (
        "queries/hwpctrl_sets.rs",
        "apply_char_format_at_cursor",
        Exempt::DelegatesTo("apply_char_format_native"),
        "좌표만 옮긴다(코드 유닛 → 글자 번호). 서식 적용과 무효화는 본문 경로 \
         (`apply_char_format_native`)와 셀 경로(`apply_char_format_in_cell_by_path`)가 한다.",
    ),
    (
        "queries/hwpctrl_sets.rs",
        "split_para_at_cursor",
        Exempt::DelegatesTo("split_paragraph_native"),
        "좌표만 옮긴다(코드 유닛 → 글자 번호). 가르기와 무효화는 본문 경로 \
         (`split_paragraph_native`)와 셀 경로(`split_paragraph_in_cell_by_path`)가 한다.",
    ),
    (
        "commands/table_ops.rs",
        "delete_table_control_native",
        Exempt::DelegatesTo("delete_control_native_impl"),
        "표만 받는지 검사하고 넘긴다. 지우기와 무효화는 `delete_control_native_impl` 이 한다.",
    ),
    (
        "commands/table_ops.rs",
        "delete_control_native",
        Exempt::DelegatesTo("delete_control_native_impl"),
        "갈래 검사 없이 넘길 뿐이다. 지우기와 무효화는 `delete_control_native_impl` 이 한다.",
    ),
    (
        "queries/hwpctrl_sets.rs",
        "delete_control_at",
        Exempt::DelegatesTo("delete_control_native"),
        "본문 문단 번호를 구역·문단으로 풀어 넘길 뿐이다. 지우기와 무효화는 아래가 한다.",
    ),
    (
        "queries/hwpctrl_sets.rs",
        "insert_text_at_cursor",
        Exempt::DelegatesTo("insert_text_native"),
        "좌표만 옮긴다(코드 유닛 → 글자 번호). 끼우기와 무효화는 본문 경로 \
         (`insert_text_native`)와 셀 경로(`insert_text_in_cell_by_path`)가 한다.",
    ),
    (
        "queries/hwpctrl_sets.rs",
        "table_merge_at_cursor",
        Exempt::DelegatesTo("merge_table_cells_native"),
        "리스트 아이디를 구역·문단·컨트롤·행·열로 풀어 넘길 뿐이다. 합치는 것과 무효화는 \
         `merge_table_cells_native` 가 한다.",
    ),
    (
        "queries/hwpctrl_sets.rs",
        "table_edit_at_cursor",
        Exempt::DelegatesTo("insert_table_row_native"),
        "리스트 아이디를 구역·문단·컨트롤·행·열로 풀어 넘길 뿐이다. 표를 고치는 것과 무효화는 \
         `insert_table_row_native`·`delete_table_row_native` 같은 표 편집 API 가 한다.",
    ),
    (
        "queries/hwpctrl_sets.rs",
        "delete_at_cursor",
        Exempt::DelegatesTo("delete_text_native"),
        "좌표만 옮긴다(코드 유닛 → 글자 번호). 삭제와 무효화는 본문 경로 \
         (`delete_text_native`)와 셀 경로(`delete_range_in_cell_by_path`)가 한다.",
    ),
    (
        "queries/hwpctrl_sets.rs",
        "apply_para_format_at_cursor",
        Exempt::DelegatesTo("apply_para_format_native"),
        "리스트 아이디를 구역·문단으로 풀어 넘길 뿐이다. 서식 적용과 무효화는 본문 경로 \
         (`apply_para_format_native`)와 셀 경로(`apply_para_format_in_cell_native`)가 한다.",
    ),
    (
        "commands/paragraph_format_path.rs",
        "apply_para_format_in_cell_by_path",
        Exempt::DelegatesTo("set_cell_para_shape_id_by_path"),
        "#7637: 중첩 셀은 문단 모양 ID 적용 함수가 구역 raw_stream을 무효화한다. \
         깊이 1은 직접 무효화하는 apply_para_format_in_cell_native에 위임한다. \
         두 저장 경로는 nested-paragraph-format의 실제 WASM HWP/HWPX 왕복으로 검증한다.",
    ),
    // ── 판정 보류 ──────────────────────────────────────────────────────────
    (
        "commands/document.rs",
        "reflow_linesegs_on_demand",
        Exempt::Pending,
        "[#2724 3.4] wasm 공개 API `reflowLinesegs`. `para.line_segs` 를 재작성하지만 \
         `raw_stream` 을 비우지 않아 `raw_stream` 보유 문서에서는 보정이 저장되지 않는다. \
         다만 docstring 이 효과를 렌더 기준으로 서술하고, studio 는 #2527 이후 이 API 를 \
         호출하지 않아 관측된 유실이 없다. 구역 전체 재직렬화(FIX-4 계열) 위험이 있어 \
         추정으로 고치지 않고 지속성 계약 확정까지 보류한다.",
    ),
    (
        "queries/bookmark_query.rs",
        "add_bookmark_at_native",
        Exempt::DelegatesTo("insert_point_at"),
        "글자 자리에 점 책갈피를 넣는다. insert_point_at이 bookmark_edited를 호출해 구역의 원본 스트림을 비운다.",
    ),
    (
        "queries/bookmark_query.rs",
        "add_bookmark_at_logical_native",
        Exempt::DelegatesTo("insert_point_at"),
        "개체 순서를 반영한 점 책갈피도 insert_point_at에서 넣고 bookmark_edited로 원본 스트림을 비운다.",
    ),
    (
        "queries/bookmark_query.rs",
        "add_block_bookmark_native",
        Exempt::DelegatesTo("wrap_field"),
        "블록 책갈피를 필드 감싸기 공통 helper에 맡긴다. 그 helper가 감싼 뒤 bookmark_edited로 구역 raw_stream을 비우고 다시 조판한다(바탕쪽은 구역 정의도 옮긴다).",
    ),
    (
        "commands/control_codes.rs",
        "erase_control_codes_native",
        Exempt::DelegatesTo("erase_control_codes_walk"),
        "조판 부호 지우기 본체(erase_control_codes_walk)가 지운 구역마다 raw_stream을 비우고 다시 조판한다.",
    ),
    (
        "commands/control_codes.rs",
        "erase_control_codes_deep_native",
        Exempt::DelegatesTo("erase_control_codes_walk"),
        "바탕쪽까지 훑는 목록의 고른 자리를 같은 본체(erase_control_codes_walk)로 지워 구역 raw_stream을 비운다.",
    ),
    (
        "queries/bookmark_query.rs",
        "insert_proof_mark_native",
        Exempt::DelegatesTo("bookmark_edited"),
        "글 자리 교정 부호는 넣은 뒤 bookmark_edited로, 범위 교정 부호는 wrap_field를 거쳐 같은 helper로 구역 raw_stream을 비우고 다시 조판한다.",
    ),
    (
        "queries/bookmark_query.rs",
        "add_index_mark_at_native",
        Exempt::DelegatesTo("bookmark_edited"),
        "색인 표시를 넣은 뒤 주소 공통 후처리에 맡긴다. 그 helper가 구역 raw_stream을 비우고 다시 조판한다(바탕쪽은 구역 정의도 옮긴다).",
    ),
    (
        "queries/bookmark_query.rs",
        "wrap_table_of_contents_native",
        Exempt::DelegatesTo("wrap_field"),
        "차례 필드를 필드 감싸기 공통 helper에 맡긴다. 그 helper가 감싼 뒤 bookmark_edited로 구역 raw_stream을 비우고 다시 조판한다.",
    ),
    (
        "queries/bookmark_query.rs",
        "unwrap_table_of_contents_native",
        Exempt::DelegatesTo("bookmark_edited"),
        "차례 필드를 푼 뒤 주소 공통 후처리에 맡긴다. 그 helper가 구역 raw_stream을 비우고 다시 조판한다.",
    ),
    (
        "queries/bookmark_query.rs",
        "rename_bookmark_native",
        Exempt::DelegatesTo("rename_bookmark_at_native"),
        "본문 책갈피의 주소를 만들어 이름 변경을 맡긴다. 변경 후 bookmark_edited가 해당 구역의 raw_stream을 비운다.",
    ),
    (
        "queries/bookmark_query.rs",
        "rename_bookmark_at_native",
        Exempt::DelegatesTo("bookmark_edited"),
        "책갈피 이름을 바꾼 뒤 주소 공통 후처리에 맡긴다. 그 helper가 구역 raw_stream을 비우고 다시 조판한다(바탕쪽은 구역 정의도 옮긴다).",
    ),
    (
        "queries/bookmark_query.rs",
        "delete_bookmark_at_native",
        Exempt::DelegatesTo("bookmark_edited"),
        "책갈피를 지운 뒤 주소 공통 후처리에 맡긴다. 그 helper가 구역 raw_stream을 비우고 다시 조판한다(바탕쪽은 구역 정의도 옮긴다).",
    ),
    (
        "commands/table_ops.rs",
        "set_table_properties_native",
        Exempt::DelegatesTo("set_table_properties_by_path_native"),
        "본문 표는 깊이 1 경로로 경로판에 맡긴다. 경로판이 구역의 raw_stream을 비운다.",
    ),
    (
        "commands/table_ops.rs",
        "paste_table_cells_native",
        Exempt::DelegatesTo("paste_table_cells_by_path"),
        "본문 표는 깊이 1 경로로 경로판에 맡긴다. 경로판이 구역의 raw_stream을 비운다.",
    ),
    (
        "commands/cell_background_image.rs",
        "set_cell_background_image_native",
        Exempt::DelegatesTo("set_cell_background_image_by_path_native"),
        "배경 그림을 넣는 경로판이 대상 구역의 원본 스트림을 비운다.",
    ),
    (
        "commands/cell_background_image.rs",
        "clear_cell_background_image_native",
        Exempt::DelegatesTo("clear_cell_background_image_by_path_native"),
        "배경 그림을 지우는 경로판이 대상 구역의 원본 스트림을 비운다.",
    ),
    (
        "commands/table_path_ops.rs",
        "apply_cell_style_by_path",
        Exempt::DelegatesTo("apply_cell_style_by_path_native"),
        "경로의 칸 스타일 적용이 대상 구역의 원본 스트림을 비운다.",
    ),
    (
        "commands/table_path_ops.rs",
        "move_table_cell_edge_by_path_native",
        Exempt::DelegatesTo("finish_path_layout"),
        "중첩 표는 finish_path_layout에서, 본문 표는 move_table_cell_edge_native에서 대상 구역의 원본 스트림을 비운다.",
    ),
    (
        "commands/table_path_ops.rs",
        "insert_table_row_by_path_native",
        Exempt::DelegatesTo("edit_table_lines_by_path"),
        "경로 편집을 맡은 공통 함수가 대상 구역의 원본 스트림을 무효화한다.",
    ),
    (
        "commands/table_path_ops.rs",
        "insert_table_column_by_path_native",
        Exempt::DelegatesTo("edit_table_lines_by_path"),
        "경로 편집을 맡은 공통 함수가 대상 구역의 원본 스트림을 무효화한다.",
    ),
    (
        "commands/table_path_ops.rs",
        "delete_table_row_by_path_native",
        Exempt::DelegatesTo("edit_table_lines_by_path"),
        "경로 편집을 맡은 공통 함수가 대상 구역의 원본 스트림을 무효화한다.",
    ),
    (
        "commands/table_path_ops.rs",
        "delete_table_column_by_path_native",
        Exempt::DelegatesTo("edit_table_lines_by_path"),
        "경로 편집을 맡은 공통 함수가 대상 구역의 원본 스트림을 무효화한다.",
    ),
    (
        "commands/table_path_ops.rs",
        "merge_table_cells_by_path_native",
        Exempt::DelegatesTo("merge_table_cells_by_path"),
        "경로 편집을 맡은 공통 함수가 대상 구역의 원본 스트림을 무효화한다.",
    ),
    (
        "commands/table_path_ops.rs",
        "split_table_cell_by_path_native",
        Exempt::DelegatesTo("edit_table_by_path"),
        "경로 편집을 맡은 공통 함수가 대상 구역의 원본 스트림을 무효화한다.",
    ),
    (
        "commands/table_path_ops.rs",
        "split_table_cell_into_by_path_native",
        Exempt::DelegatesTo("split_table_cells_by_path"),
        "경로 편집을 맡은 공통 함수가 대상 구역의 원본 스트림을 무효화한다.",
    ),
    (
        "commands/table_path_ops.rs",
        "split_table_cells_in_range_by_path_native",
        Exempt::DelegatesTo("split_table_cells_by_path"),
        "경로 편집을 맡은 공통 함수가 대상 구역의 원본 스트림을 무효화한다.",
    ),
    (
        "commands/table_path_ops.rs",
        "set_cell_properties_by_path_native",
        Exempt::DelegatesTo("set_cell_properties_by_cell_path_native"),
        "경로 편집을 맡은 공통 함수가 대상 구역의 원본 스트림을 무효화한다.",
    ),
    (
        "commands/table_path_ops.rs",
        "apply_cell_border_fill_ids_by_path_native",
        Exempt::DelegatesTo("apply_cell_border_fill_ids_by_cell_path_native"),
        "경로 편집을 맡은 공통 함수가 대상 구역의 원본 스트림을 무효화한다.",
    ),
    (
        "commands/table_ops.rs",
        "set_cell_zone_properties_by_path_native",
        Exempt::DelegatesTo("set_cell_zone_properties_at_path_native"),
        "경로 편집을 맡은 공통 함수가 대상 구역의 원본 스트림을 무효화한다.",
    ),
    (
        "commands/table_path_ops.rs",
        "equalize_table_cell_sizes_by_path",
        Exempt::DelegatesTo("edit_table_by_path"),
        "깊이 1은 평면 API에, 칸 안·머리말 표는 경로 표 편집 helper에 맡긴다.",
    ),
    (
        "commands/table_path_ops.rs",
        "copy_table_cells_by_path",
        Exempt::SessionState,
        "셀 블록을 내부 클립보드에 담을 뿐 문서를 바꾸지 않는다.",
    ),
    (
        "commands/table_path_ops.rs",
        "copy_table_cells_transposed_by_path",
        Exempt::SessionState,
        "행/열 바꿈 버퍼에 담을 뿐 문서를 바꾸지 않는다.",
    ),
    (
        "commands/table_path_ops.rs",
        "paste_table_cells_transposed_by_path",
        Exempt::DelegatesTo("relayout_table_cells_by_path"),
        "깊이 1은 평면 API에, 칸 안·머리말 표는 다시 짜는 helper에 맡긴다. helper가 구역의 raw_stream을 비운다.",
    ),
    (
        "commands/table_path_ops.rs",
        "transpose_table_cells_in_place_by_path",
        Exempt::DelegatesTo("relayout_table_cells_by_path"),
        "깊이 1은 평면 API에, 칸 안·머리말 표는 다시 짜는 helper에 맡긴다. helper가 구역의 raw_stream을 비운다.",
    ),
    (
        "commands/table_path_ops.rs",
        "edit_table_lines_by_path",
        Exempt::DelegatesTo("edit_table_by_path"),
        "깊이 1은 평면 표 편집에, 칸 안·머리말 표는 경로 표 편집 helper에 위임한다. helper가 구역의 raw_stream을 비운다.",
    ),
    (
        "commands/table_path_ops.rs",
        "merge_table_cells_by_path",
        Exempt::DelegatesTo("edit_table_by_path"),
        "깊이 1은 평면 표 편집에, 칸 안·머리말 표는 경로 표 편집 helper에 위임한다. helper가 구역의 raw_stream을 비운다.",
    ),
    (
        "commands/table_path_ops.rs",
        "split_table_cells_by_path",
        Exempt::DelegatesTo("edit_table_by_path"),
        "깊이 1은 평면 표 편집에, 칸 안·머리말 표는 경로 표 편집 helper에 위임한다. helper가 구역의 raw_stream을 비운다.",
    ),
    (
        "commands/object_ops/common.rs",
        "insert_new_number_native",
        Exempt::DelegatesTo("insert_new_number_of_kind_native"),
        "쪽 번호 종류로 번호 종류를 받는 새 번호 넣기에 위임한다. 위임 대상이 구역의 raw_stream을 비운다.",
    ),
    (
        "commands/object_ops/common.rs",
        "insert_new_number_of_kind_native",
        Exempt::DelegatesTo("insert_new_number_in_slot_native"),
        "그 글자 자리 개체 모두 뒤를 고른 캐럿 자리 새 번호 넣기에 위임한다. 위임 대상이 구역의 raw_stream을 비운다.",
    ),
    (
        "commands/object_ops/picture.rs",
        "get_picture_effects_native",
        Exempt::SessionState,
        "그림 효과를 읽기만 한다. 셀·머리말 경로 해석기가 가변 참조를 돌려줘 &mut self일 뿐 문서 IR을 바꾸지 않는다.",
    ),
    (
        "hyperlink.rs",
        "insert_hwp_hyperlink_native",
        Exempt::DelegatesTo("insert_hyperlink_command"),
        "한글 문서 링크 Command를 공통 삽입 경로에 넘긴다. 대상 번호를 새로 매기면 set_link_object_id가 구역 raw_stream을 따로 무효화한다.",
    ),
    (
        "hyperlink.rs",
        "cross_reference_target_id_native",
        Exempt::DelegatesTo("set_link_object_id"),
        "상호 참조 대상의 인스턴스 ID를 읽고, 새로 매길 때만 set_link_object_id에 맡긴다. 그 함수가 구역 raw_stream을 무효화한다.",
    ),
    (
        "hyperlink.rs",
        "insert_file_hyperlink_native",
        Exempt::DelegatesTo("insert_hyperlink_command"),
        "외부 파일 링크 Command를 공통 삽입 경로에 넘긴다. 그 경로가 commit helper로 구역 raw_stream과 페이지 캐시를 무효화한다.",
    ),
    (
        "commands/clipboard.rs",
        "save_internal_clipboard_native",
        Exempt::SessionState,
        "내부 클립보드와 붙이기 횟수를 비켜 두는 편집 세션 상태만 바꾼다.",
    ),
    (
        "commands/clipboard.rs",
        "restore_internal_clipboard_native",
        Exempt::SessionState,
        "비켜 둔 내부 클립보드와 붙이기 횟수만 되돌린다.",
    ),
    (
        "commands/table_ops.rs",
        "copy_table_cells_native",
        Exempt::SessionState,
        "셀 블록 복사 — 블록만 남긴 표 사본을 `self.clipboard` 에만 기록(표 복사 copy_control_native 와 같다).",
    ),
    (
        "commands/text_editing.rs",
        "insert_text_in_cell_by_path",
        Exempt::DelegatesTo("insert_text_in_cell_by_path_at"),
        "얇은 래퍼 — 개체 뒤 여부만 false 로 넘기고 삽입·무효화는 `_at` 이 수행.",
    ),
    (
        "commands/table_formula.rs",
        "set_table_cell_formula",
        Exempt::DelegatesTo("set_table_cell_formula_by_path"),
        "본문 표 주소를 한 마디 셀 경로로 바꿔 셀 경로 함수에 위임한다. 그 함수가 대상 구역의 raw_stream을 비운다.",
    ),
    (
        "commands/table_formula.rs",
        "remove_table_cell_formulas",
        Exempt::DelegatesTo("remove_table_cell_formulas_by_path"),
        "본문 표 주소를 한 마디 셀 경로로 바꿔 셀 경로 함수에 위임한다. 그 함수가 대상 구역의 raw_stream을 비운다.",
    ),
    (
        "commands/table_formula.rs",
        "recalculate_table_formulas",
        Exempt::DelegatesTo("recalculate_table_formulas_by_path"),
        "본문 표 주소를 한 마디 셀 경로로 바꿔 셀 경로 함수에 위임한다. 그 함수가 대상 구역의 raw_stream을 비운다.",
    ),
    (
        "commands/table_ops.rs",
        "set_cell_properties_by_cell_path_native",
        Exempt::DelegatesTo("set_cell_properties_at_path_native"),
        "셀 경로 표 자리로 셀 속성 공통 함수에 위임한다. 공통 함수가 구역의 raw_stream을 비운다.",
    ),
    (
        "commands/table_ops.rs",
        "apply_cell_border_fill_ids_native",
        Exempt::DelegatesTo("apply_cell_border_fill_ids_at"),
        "본문 표 자리로 테두리 id 대입 공통 함수에 위임한다. 공통 함수가 구역의 raw_stream을 비운다.",
    ),
    (
        "commands/table_ops.rs",
        "apply_cell_border_fill_ids_by_cell_path_native",
        Exempt::DelegatesTo("apply_cell_border_fill_ids_at"),
        "셀 경로 표 자리로 테두리 id 대입 공통 함수에 위임한다. 공통 함수가 구역의 raw_stream을 비운다.",
    ),
    (
        "commands/object_ops/picture.rs",
        "assign_picture_image_native",
        Exempt::DelegatesTo("set_picture_image"),
        "새 BinData로 그림 이미지 공통 함수에 위임한다. 공통 함수가 구역의 raw_stream을 비운다.",
    ),
    (
        "commands/object_ops/picture.rs",
        "replace_picture_image_native",
        Exempt::DelegatesTo("set_picture_image"),
        "제자리 바꾸기로 그림 이미지 공통 함수에 위임한다. 공통 함수가 구역과 DocInfo의 raw_stream을 비운다.",
    ),
    (
        "hyperlink.rs",
        "insert_hyperlink_mail_as_web_native",
        Exempt::DelegatesTo("insert_hyperlink_command"),
        "웹 꼴 메일 Command를 만든 뒤 하이퍼링크 넣기 공통 함수에 위임한다. 공통 함수가 구역의 raw_stream을 비운다.",
    ),
    (
        "queries/document_info.rs",
        "set_ccl_license_mark",
        Exempt::SurgicalRawEdit,
        "저작권 표시는 구역·DocInfo 밖 저장 자리다. HWP FileHeader 원문(raw_data)이나 HWPX 머리 꼬리 원문을 직접 고쳐 쓴다.",
    ),
    (
        "queries/document_info.rs",
        "set_kogl_license_mark",
        Exempt::SurgicalRawEdit,
        "저작권 표시는 구역·DocInfo 밖 저장 자리다. HWP FileHeader 원문(raw_data)이나 HWPX 머리 꼬리 원문을 직접 고쳐 쓴다.",
    ),
    (
        "queries/document_link.rs",
        "set_document_link_json",
        Exempt::SurgicalRawEdit,
        "document_link::set이 HWP의 _LinkDoc 스트림을 직접 쓰거나 HWPX 머리말 XML을 고치고 DocInfo의 raw_stream_dirty를 설정한다.",
    ),
    (
        "queries/hwpctrl_sets.rs",
        "insert_auto_number_at_cursor",
        Exempt::DelegatesTo("insert_auto_number_at"),
        "커서 좌표를 구역·문단·글자 자리로 풀어 insert_auto_number_at 에 맡긴다. 그 함수가 구역의 raw_stream을 비운다.",
    ),
];
