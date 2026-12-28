R='/Users/kkomi/.cache/hannote-parity/sync-l566/nested-wt/'
def sub(f,*prs):
    s=open(R+f,encoding='utf-8').read()
    for a,b in prs:
        assert s.count(a)==1,(f,s.count(a),a[:80])
        s=s.replace(a,b)
    open(R+f,'w',encoding='utf-8').write(s)
sub('src/renderer/pagination.rs',
('''    /// 줄인 높이(px).
    pub trim: f64,
}
crate::storage::clone_fields!(NestedRowTrim, {cell_index, para_index, child_row, trim});
''','''    /// 줄인 높이(px).
    pub trim: f64,
    /// 쪽 경계에 걸친 병합 칸마다 이 조각이 가진 유닛 창. 다음 조각은 그 끝에서 이어 그린다.
    pub spans: Vec<StraddleCellCarry>,
}
crate::storage::clone_fields!(NestedRowTrim, {cell_index, para_index, child_row, trim, spans});
'''))
sub('src/renderer/typeset/notes/endnotes/replay_resume.rs',
('''            child_row,
            trim,
        } = trim;
''','''            child_row,
            trim,
            spans,
        } = trim;
'''),
('''        words.real(*trim);
    }
    words.real(*caption_height);
''','''        words.real(*trim);
        words.count(spans.len());
        for span in spans {
            let (start, end) = span.fragment_cut.unwrap_or_default();
            words.count(span.cell_index);
            words.count(start);
            words.count(end);
        }
    }
    words.real(*caption_height);
'''))
sub('src/document_core/queries/cursor_rect.rs',
('''        let fragment_measurement =
            pt_mt
                .zip(fragment_row_heights.as_deref())
                .map(|(measured, rows)| {
                    let mut measured = measured.clone();
                    measured.row_heights = rows.to_vec();
                    measured.fragment_block_frames = fragment_block_frames.clone();
                    measured.nested_row_trims =
                        crate::renderer::pagination::NestedRowTrims::slice(nested_row_trims)
                            .to_vec();
                    measured
                });
''','''        let nested_row_trims =
            crate::renderer::pagination::NestedRowTrims::slice(nested_row_trims);
        let fragment_measurement = pt_mt
            .filter(|_| fragment_row_heights.is_some() || !nested_row_trims.is_empty())
            .map(|measured| {
                let mut measured = measured.clone();
                if let Some(rows) = fragment_row_heights {
                    measured.row_heights = rows.to_vec();
                    measured.fragment_block_frames = fragment_block_frames.clone();
                }
                measured.nested_row_trims = nested_row_trims.to_vec();
                measured
            });
'''))
