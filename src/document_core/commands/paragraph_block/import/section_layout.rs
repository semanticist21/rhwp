use super::{invalid, resources::Resources, validation, ImportParagraphBlockLimits};
use crate::document_core::DocumentCore;
use crate::error::HwpError;
use crate::model::{
    document::Document,
    memo_shape::{memo_shapes, set_memo_shapes},
};

impl DocumentCore {
    /// 끼워 넣은 구역의 쪽 모양과 첫 단 모양을 옮긴다. 원본 파일의 표·그림 번호를 대상 문서의 번호로 바꾼다.
    pub fn import_section_layout_native(
        &mut self,
        source: &Document,
        from: usize,
        to: usize,
        replace_empty: bool,
    ) -> Result<(), HwpError> {
        let src = source
            .sections
            .get(from)
            .ok_or_else(|| invalid("끼워 넣을 구역을 찾지 못했습니다"))?;
        if to > self.document.sections.len() {
            return Err(invalid("구역을 끼울 위치를 찾지 못했습니다"));
        }
        let has_masters = !src.section_def.master_pages.is_empty();
        let (base_mask, tail_mask) = src.raw_master_release_plan();
        // 양식의 원본 구역에서 모델이 소유하는 바탕쪽 목록만 다시 쓸 수 있다.
        // 구역 정의와 같은 깊이에 놓인 알려지지 않은 형제 레코드는 바탕쪽 문단에 속하지 않는다.
        // 목록 머리 자체도 파서가 읽은 원본 머리와 짝지어, 잘리거나 모델에 없는 목록을 버리지 않는다.
        let mut headers: Vec<&[u8]> = src
            .section_def
            .master_pages
            .iter()
            .map(|master| master.raw_list_header.as_slice())
            .collect();
        let mut known_master_records = |records: &[crate::model::document::RawRecord]| {
            use crate::parser::tags::{HWPTAG_LIST_HEADER, HWPTAG_PARA_HEADER};
            let Some(first) = records.first() else {
                return true;
            };
            if first.tag_id != HWPTAG_LIST_HEADER {
                return false;
            }
            for record in records {
                if record.level < first.level {
                    return false;
                }
                if record.level > first.level || record.tag_id == HWPTAG_PARA_HEADER {
                    continue;
                }
                if record.tag_id != HWPTAG_LIST_HEADER {
                    return false;
                }
                let Some(index) = headers
                    .iter()
                    .position(|head| *head == record.data.as_slice())
                else {
                    return false;
                };
                headers.swap_remove(index);
            }
            true
        };
        let children_supported = src.section_def.extra_child_records.is_empty()
            || (has_masters
                && base_mask
                    .as_ref()
                    .is_some_and(|mask| mask.first() == Some(&true))
                && known_master_records(&src.section_def.extra_child_records));
        let tail_supported = src.trailing_lists.as_ref().is_none_or(|tail| {
            tail.records.is_empty()
                || (has_masters
                    && tail_mask.as_ref().is_some_and(|mask| {
                        mask.len() == tail.records.len() && mask.iter().all(|&master| master)
                    })
                    && tail
                        .record_groups()
                        .all(|(_, group)| known_master_records(group)))
        });
        if !children_supported || !tail_supported {
            return Err(invalid(
                "확장 조판 정보가 있는 구역은 쪽 모양을 유지해 끼워 넣을 수 없습니다",
            ));
        }
        let limits = ImportParagraphBlockLimits::default();
        let reachable = validation::layout_resources(source, from, limits.block.max_document_nodes)
            .map_err(|e| invalid(e.to_string()))?;
        let mut def = src.section_def.clone();
        def.extra_child_records.clear();
        def.master_pages.clear();
        let resources = Resources::prepare(
            source,
            &self.document,
            &reachable,
            def.outline_numbering_id,
            limits,
            None,
        )?;
        if def.outline_numbering_id != 0 {
            def.outline_numbering_id =
                resources.id16(validation::Resource::Number(def.outline_numbering_id))?;
        }
        for fill in
            std::iter::once(&mut def.page_border_fill).chain(&mut def.extra_page_border_fills)
        {
            fill.border_fill_id = resources.border(fill.border_fill_id)?;
        }
        if let Some(show) = &mut def.presentation {
            resources.fill(&mut show.fill)?;
            if let Some(id) = show.sound_bin_id() {
                let target = resources.id16(validation::Resource::Image(id))?;
                show.sound_id_ref = format!("image{target}");
            }
        }
        let mut add_memo = None;
        if def.memo_shape_id > 0 {
            let shape = memo_shapes(&source.doc_info)
                .get(usize::from(def.memo_shape_id - 1))
                .copied()
                .ok_or_else(|| invalid("끼워 넣을 구역의 메모 모양을 찾지 못했습니다"))?;
            let mut shapes = memo_shapes(&self.document.doc_info);
            let index = shapes
                .iter()
                .position(|s| s == &shape)
                .unwrap_or(shapes.len());
            def.memo_shape_id =
                u16::try_from(index + 1).map_err(|_| invalid("메모 모양이 너무 많습니다"))?;
            if index == shapes.len() {
                shapes.push(shape);
                add_memo = Some(shapes);
            }
        }
        // 바탕쪽 안 차트의 저장소를 옮기다가 실패해도 쪽 모양과 중간에 추가한 자원까지 복원한다.
        // 실행 취소 저장소에 임시 스냅샷을 넣으면 사용자의 가장 오래된 실행 취소가 밀린다.
        let restore = has_masters.then(|| {
            (
                self.document.clone(),
                self.text_reflowed_table_paths_for_snapshot(),
                self.loaded_rows(),
            )
        });
        resources.reserve(&mut self.document)?;
        let binary_changed = !resources.binaries.is_empty();
        resources.commit(&mut self.document);
        if binary_changed {
            self.bump_bin_data_epoch();
        }
        if let Some(shapes) = add_memo {
            set_memo_shapes(&mut self.document.doc_info, &shapes);
        }
        // 옮긴 자원과 메모 모양은 DocInfo 에 들었다. 원본 DocInfo 스트림을 그대로 다시 쓰지 않는다.
        self.document.doc_info.raw_stream_dirty = true;
        self.rebuild_resolved_styles();
        self.insert_imported_section(
            to,
            def,
            Self::find_initial_column_def(&src.paragraphs),
            replace_empty,
        );
        if let Some((original, reflowed, loaded_rows)) = restore {
            if let Err(error) = self.import_master_pages_from_section(to, source, from) {
                self.document = original;
                self.restore_text_reflowed_tables_from_snapshot(&reflowed);
                self.bump_bin_data_epoch();
                self.rebuild_derived_state_after(loaded_rows);
                return Err(error);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blank() -> DocumentCore {
        let mut doc = DocumentCore::new_empty();
        doc.create_blank_document_native().unwrap();
        doc
    }

    #[test]
    fn import_section_layout_keeps_each_source_master_through_hwp_and_hwpx() {
        let mut source = blank();
        source.split_section_native(0, 0, 0).unwrap();
        for (sec, name) in ["첫 구역 바탕", "둘째 구역 바탕"].iter().enumerate() {
            source
                .create_master_page_native(sec, r#"{"applyTo":0}"#)
                .unwrap();
            source
                .insert_text_in_header_footer_native(sec, false, 16, 0, 0, name)
                .unwrap();
        }
        for original in [
            source.export_hwp_native().unwrap(),
            source.export_hwpx_native().unwrap(),
        ] {
            let source = DocumentCore::from_bytes(&original).unwrap();
            let mut target = blank();
            for sec in 0..2 {
                target
                    .import_section_layout_native(source.document(), sec, sec + 1, false)
                    .unwrap();
            }
            for saved in [
                target.export_hwp_native().unwrap(),
                target.export_hwpx_native().unwrap(),
            ] {
                let reopened = DocumentCore::from_bytes(&saved).unwrap();
                assert!(reopened.document.sections[0]
                    .section_def
                    .master_pages
                    .is_empty());
                for (sec, name) in ["첫 구역 바탕", "둘째 구역 바탕"].iter().enumerate()
                {
                    assert_eq!(
                        reopened.document.sections[sec + 1].section_def.master_pages[0].paragraphs
                            [0]
                        .text,
                        *name
                    );
                }
            }
        }
    }

    #[test]
    fn import_section_layout_rejects_unowned_records_and_invalid_master_resources_atomically() {
        let mut source = blank();
        source
            .create_master_page_native(0, r#"{"applyTo":0}"#)
            .unwrap();
        let mut target = blank();
        let original = format!("{:?}", target.document());
        source.document.sections[0]
            .section_def
            .extra_child_records
            .push(crate::model::document::RawRecord {
                tag_id: 1,
                level: 1,
                data: vec![3],
            });
        assert!(target
            .import_section_layout_native(source.document(), 0, 1, false)
            .is_err());
        assert_eq!(format!("{:?}", target.document()), original);
        source.document.sections[0]
            .section_def
            .extra_child_records
            .clear();
        let mut raw = DocumentCore::from_bytes(&source.export_hwp_native().unwrap()).unwrap();
        let records = &mut raw.document.sections[0].section_def.extra_child_records;
        let level = records[0].level;
        records.push(crate::model::document::RawRecord {
            tag_id: 650,
            level,
            data: vec![2],
        });
        assert!(target
            .import_section_layout_native(raw.document(), 0, 1, false)
            .is_err());
        assert_eq!(format!("{:?}", target.document()), original);
        let def = &mut source.document.sections[0].section_def;
        def.master_pages[0].paragraphs[0].para_shape_id = u16::MAX;
        assert!(target
            .import_section_layout_native(source.document(), 0, 1, false)
            .is_err());
        assert_eq!(format!("{:?}", target.document()), original);
    }

    #[test]
    fn import_section_layout_maps_page_and_column_resources_and_rejects_invalid_references() {
        let mut source = blank();
        source
            .set_page_def_native(0, r#"{"landscape":true,"marginLeft":7200}"#)
            .unwrap();
        source.set_column_def_native(0, 2, 0, true, 1000).unwrap();
        let mut target = blank();

        let before = target.get_page_def_native(0).unwrap();
        target
            .import_section_layout_native(source.document(), 0, 1, false)
            .unwrap();
        assert_eq!(target.get_page_def_native(0).unwrap(), before);
        assert_eq!(
            source.get_page_def_native(0).unwrap(),
            target.get_page_def_native(1).unwrap()
        );
        assert_eq!(
            DocumentCore::find_initial_column_def(&target.document.sections[1].paragraphs)
                .column_count,
            2
        );
        let fill = target.document.sections[1]
            .section_def
            .page_border_fill
            .border_fill_id;
        let src_id = source.document.sections[0]
            .section_def
            .page_border_fill
            .border_fill_id;
        if src_id > 0 {
            assert!(fill > 0);
            assert_eq!(
                target.document.doc_info.border_fills[usize::from(fill - 1)].attr,
                source.document.doc_info.border_fills[usize::from(src_id - 1)].attr
            );
        }
        source.document.sections[0]
            .section_def
            .page_border_fill
            .border_fill_id = u16::MAX;
        let previous = target.get_page_def_native(1).unwrap();
        assert!(target
            .import_section_layout_native(source.document(), 0, 1, false)
            .is_err());
        assert_eq!(target.get_page_def_native(1).unwrap(), previous);
    }
}
