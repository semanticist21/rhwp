import re
R='/Users/kkomi/.cache/hannote-parity/sync-l566/nested-wt/'
def sub(f,*prs):
    t=open(R+f,encoding='utf-8').read()
    for a,b,*n in prs:
        n=n[0] if n else 1
        assert t.count(a)==n,(f,t.count(a),a[:80])
        t=t.replace(a,b)
    open(R+f,'w',encoding='utf-8').write(t)
sub('src/renderer/layout/table_partial/nested_row_trims.rs',('''            for span in &mut spans {
''','''            eprintln!("NCD child rows {row_lo}..{row_hi} units {:?} frame_bottom {:.2} page_bottom {page_bottom:.2} header {:.2} spans {:?} cuts {start_cut:?} {end_cut:?}", window.units, window.frame_bottom, self.resolved_nested_header_height(child, row_lo, styles), spans.iter().map(|s| (s.cell_index, s.fragment_cut)).collect::<Vec<_>>());
            for span in &mut spans {
'''),('''                if let Some(origin) = self
                    .page_origin_within''','''                eprintln!("NCD   cell {} top {top:.2} room {:.2} units {:?}", span.cell_index, page_bottom - top, self.cell_units(cell, child, styles).iter().map(|u| u.height).collect::<Vec<_>>());
                if let Some(origin) = self
                    .page_origin_within'''))
sub('src/renderer/typeset/table/continuation/fragment/emit.rs',('''            let cut = crate::renderer::layout::FragmentCut {
                start_row: cursor_row,
                end_row,
''','''            eprintln!("NCD emit rows {cursor_row}..{end_row} partial {partial_height:.2} limit {split_end_limit:.2} reserved {split_end_reserved:.2} before {height_before_cut_row:?} avail {avail_for_rows:.2} header {header_overhead:.2} room {:.2} blank {blank_frame_for_rows:?} drawn {drawn_end_row:?} block {split_block_start:?} body {:.2}", page_end_room(partial_height), st.base_available_height());
            let cut = crate::renderer::layout::FragmentCut {
                start_row: cursor_row,
                end_row,
'''))
sub('src/renderer/layout/table_layout.rs',('''                            let span_allows_cut = if starts_span {
''','''                            if starts_span && !prior_span {
                                eprintln!("NCD row {ri} edited {edited_line_cut} plainlines {row_has_plain_line_cuts} source {row_has_plain_source_boundary} keeps {parent_keeps_child_source_frame} restart {plain_restart_cut:?} inpara {row_has_stored_in_paragraph_cut} objframe {stored_object_frame_row:?} driver {driver:?} rh {rh:.1} decl {row_declared_px:.1} cells {:?} session {} reflow {reflow_child_frames}", row_cells.iter().zip(&row_units).map(|(c, u)| (c.col, c.row_span, u.len(), u.iter().map(|u| u.height).sum::<f64>() as i32)).collect::<Vec<_>>(), self.profile.get().session_edited());
                            }
                            let span_allows_cut = if starts_span {
'''))
