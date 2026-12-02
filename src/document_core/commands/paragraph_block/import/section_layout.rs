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
        if !src.section_def.master_pages.is_empty()
            || !src.section_def.extra_child_records.is_empty()
        {
            return Err(invalid(
                "바탕쪽이나 확장 조판 정보가 있는 구역은 쪽 모양을 유지해 끼워 넣을 수 없습니다",
            ));
        }
        let limits = ImportParagraphBlockLimits::default();
        let reachable = validation::layout_resources(source, from, limits.block.max_document_nodes)
            .map_err(|e| invalid(e.to_string()))?;
        let mut def = src.section_def.clone();
        let resources = Resources::prepare(
            source,
            &self.document,
            &reachable,
            def.outline_numbering_id,
            limits,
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
