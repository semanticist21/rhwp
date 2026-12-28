//! 관계형: PDF 칸 테두리 그림이 든 표의 줄·칸 편집 뒤 그림 소유, 셀 배치, 두 형식 저장을 편집 전과 비교한다.
//! 주석 갱신: 2026-12-03 08:47 KST.
//! 직전 파일 변경: 09165963e409723c81d7e2e542ad44ff32835ddb (2026-12-03 06:32:28 +09:00).
//! 생성 PDF 원본의 편집 상태 검사이며 실물 조판의 px 좌표나 Print 일치율을 고정하지 않는다.
#![cfg(feature = "pdf-import")]
use rhwp::{
    model::{border_paint, control::Control, style::BorderLineType, table::Table},
    parser::pdf::PdfImportOptions,
    DocumentCore,
};
fn load() -> DocumentCore {
    DocumentCore::from_pdf_bytes(
        &std::fs::read(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("pdf/issue7998/retained-border-structure/retained-pen.pdf"),
        )
        .unwrap(),
        &PdfImportOptions::default(),
    )
    .unwrap()
}
fn root(c: &DocumentCore) -> (usize, &Table) {
    c.document().sections[0].paragraphs[0]
        .controls
        .iter()
        .enumerate()
        .find_map(|(i, c)| {
            if let Control::Table(t) = c {
                Some((i, t.as_ref()))
            } else {
                None
            }
        })
        .unwrap()
}
fn text(ps: &[rhwp::model::paragraph::Paragraph]) -> String {
    let mut out = String::new();
    for p in ps {
        out.push_str(&p.text);
        for ctrl in &p.controls {
            if let Control::Table(t) = ctrl {
                for cell in &t.cells {
                    out.push_str(&text(&cell.paragraphs));
                }
            }
            if let Control::Shape(shape) = ctrl {
                if let Some(tb) = shape.drawing().and_then(|d| d.text_box.as_ref()) {
                    out.push_str(&text(&tb.paragraphs));
                }
            }
        }
    }
    out
}
fn child(c: &DocumentCore) -> serde_json::Value {
    root(c)
        .1
        .cells
        .iter()
        .flat_map(|c| &c.paragraphs)
        .flat_map(|p| &p.controls)
        .find_map(|c| {
            if let Control::Table(t) = c {
                Some(serde_json::to_value(t).unwrap())
            } else {
                None
            }
        })
        .unwrap()
}
fn apply(c: &mut DocumentCore, mode: usize) -> Result<String, rhwp::error::HwpError> {
    let ci = root(c).0;
    match mode {
        0 => c.insert_table_row_native(0, 0, ci, 0, false),
        1 => c.insert_table_row_native(0, 0, ci, 0, true),
        2 => c.insert_table_column_native(0, 0, ci, 0, false),
        3 => c.insert_table_column_native(0, 0, ci, 0, true),
        4 => c.delete_table_row_native(0, 0, ci, 1),
        _ => c.delete_table_column_native(0, 0, ci, 1),
    }
}
fn load_other(name: &str) -> DocumentCore {
    let bytes = std::fs::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(format!(
            "pdf/issue7998/retained-border-structure/{name}.pdf"
        )),
    )
    .unwrap();
    DocumentCore::from_pdf_bytes(&bytes, &PdfImportOptions::default()).unwrap()
}
fn tagged(c: &DocumentCore) -> usize {
    // 그림 소유가 하나도 없으면 기록 자체가 없다.
    border_paint::encode(c.document()).unwrap().map_or(0, |b| {
        u32::from_le_bytes(b[8..12].try_into().unwrap()) as usize
    })
}
fn owned_bands(c: &DocumentCore) {
    let t = root(c).1;
    for cell in &t.cells {
        let fill = &c.document().doc_info.border_fills[cell.border_fill_id as usize - 1];
        assert!(
            fill.borders[..4]
                .iter()
                .all(|b| b.line_type == BorderLineType::None),
            "nonstandard ink must not be rounded to a native BorderFill bucket"
        );
        assert_eq!(cell.paragraphs.iter().flat_map(|p| &p.controls).filter(|ctrl|
            matches!(ctrl, Control::Shape(s) if s.common().cell_border_paint.is_some())).count(), 4);
    }
    assert_eq!(
        tagged(c),
        4 * t.cells.len() + 2 * usize::from(t.row_count + t.col_count),
        "every cell half and the physical outside half keeps its current owner"
    );
}

#[test]
fn inserted_units_inherit_nonstandard_ink_without_cloning_content() {
    for mode in 0..4 {
        let mut c = load();
        let before = text(&c.document().sections[0].paragraphs);
        let nested = child(&c);
        apply(&mut c, mode).unwrap();
        owned_bands(&c);
        assert_eq!(child(&c), nested);
        assert_eq!(text(&c.document().sections[0].paragraphs), before);
        let t = root(&c).1;
        assert_eq!(
            (t.row_count, t.col_count),
            if mode < 2 { (3, 2) } else { (2, 3) }
        );
        for cell in &t.cells {
            if (mode < 2 && cell.row == if mode == 0 { 0 } else { 1 })
                || (mode >= 2 && cell.col == if mode == 2 { 0 } else { 1 })
            {
                assert!(
                    cell.paragraphs.iter().all(|p| {
                        p.text.is_empty() && p.controls.iter().all(|ctrl|
                    matches!(ctrl,Control::Shape(s) if s.common().cell_border_paint.is_some()))
                    }),
                    "new cells inherit border ink, not text or the nested table"
                );
            }
        }
    }
}

#[test]
fn deletion_preserves_survivors_and_inserting_then_deleting_preserves_topology() {
    for mode in 0..6 {
        let mut c = load();
        let before = text(&c.document().sections[0].paragraphs);
        let nested = child(&c);
        apply(&mut c, mode).unwrap();
        if mode < 4 {
            let ci = root(&c).0;
            if mode < 2 {
                c.delete_table_row_native(0, 0, ci, if mode == 0 { 0 } else { 1 })
                    .unwrap();
            } else {
                c.delete_table_column_native(0, 0, ci, if mode == 2 { 0 } else { 1 })
                    .unwrap();
            }
            assert_eq!((root(&c).1.row_count, root(&c).1.col_count), (2, 2));
            assert_eq!(text(&c.document().sections[0].paragraphs), before);
        } else {
            let got = text(&c.document().sections[0].paragraphs);
            assert!(
                got.contains("BEFORE CHILD")
                    && got.contains("AFTER CHILD")
                    && got.contains("OUTSIDE AFTER")
            );
            assert!(!got.contains("LOWER RIGHT"));
            assert_eq!(got.contains("UPPER RIGHT"), mode == 4);
            assert_eq!(got.contains("LOWER LEFT"), mode == 5);
            assert_eq!(root(&c).1.cells.len(), 2);
        }
        assert_eq!(child(&c), nested);
        owned_bands(&c);
    }
}

#[test]
fn both_saves_keep_owned_ink_and_hwp_top_level_shape_header_contract() {
    for mode in 0..6 {
        let mut c = load();
        apply(&mut c, mode).unwrap();
        let want = text(&c.document().sections[0].paragraphs);
        for (hwp, bytes) in [
            (true, c.export_hwp_with_adapter_snapshot().unwrap()),
            (false, c.export_hwpx_native().unwrap()),
        ] {
            let mut n = DocumentCore::from_bytes(&bytes).unwrap();
            owned_bands(&n);
            assert_eq!(text(&n.document().sections[0].paragraphs), want);
            if hwp {
                // Independent HWP record contract, confirmed by the maintainer's
                // corruption/normal-open pair, not the permissive rhwp parser.
                let parent = &n.document().sections[0].paragraphs[0];
                let controls = parent.controls.iter().chain(
                    root(&n)
                        .1
                        .cells
                        .iter()
                        .flat_map(|c| &c.paragraphs)
                        .flat_map(|p| &p.controls),
                );
                let mut count = 0;
                for ctrl in controls {
                    if let Control::Shape(s) = ctrl {
                        if s.common().cell_border_paint.is_some()
                            || s.common().outside_cell_border_paint.is_some()
                        {
                            assert!(
                                s.drawing().unwrap().shape_attr.is_two_ctrl_id,
                                "new top-level shapes require two IDs in SHAPE_COMPONENT"
                            );
                            count += 1;
                        }
                    }
                }
                assert_eq!(count, tagged(&n));
            }
            let ci = root(&n).0;
            n.insert_table_row_native(0, 0, ci, 0, true).unwrap();
            n.delete_table_row_native(0, 0, ci, 1).unwrap();
            owned_bands(&n);
        }
    }
}

#[test]
fn source_units_color_and_repeat_edits_do_not_accumulate_pen_drift() {
    // PDF declarations 0.50pt/0.51pt = 50/51HU; independent integer crop
    // projection permits one HU, not rounding to the nearest native style.
    for (name, pen, color) in [("retained-pen", 50i64, 0u32), ("odd-blue", 51, 0x996633)] {
        let mut c = load_other(name);
        apply(&mut c, 1).unwrap();
        for bytes in [
            c.export_hwp_with_adapter_snapshot().unwrap(),
            c.export_hwpx_native().unwrap(),
        ] {
            let mut n = DocumentCore::from_bytes(&bytes).unwrap();
            let nested = child(&n);
            let want = text(&n.document().sections[0].paragraphs);
            let mut first = None;
            for _ in 0..3 {
                for cell in &root(&n).1.cells {
                    let mut widths = [0; 4];
                    for ctrl in cell.paragraphs.iter().flat_map(|p| &p.controls) {
                        if let Control::Shape(s) = ctrl {
                            if let Some(tag) = s.common().cell_border_paint {
                                use border_paint::CellSide::*;
                                let i = match tag.side {
                                    Left => 0,
                                    Right => 1,
                                    Top => 2,
                                    Bottom => 3,
                                };
                                widths[i] = if i < 2 {
                                    s.common().width
                                } else {
                                    s.common().height
                                };
                                assert_eq!(
                                    s.drawing().unwrap().fill.solid.unwrap().background_color,
                                    color
                                );
                            }
                        }
                    }
                    let observed = [widths[0] + widths[1], widths[2] + widths[3]];
                    assert!(observed.iter().all(|&w| (i64::from(w) - pen).abs() <= 1));
                    assert_eq!(*first.get_or_insert(observed), observed);
                }
                let ci = root(&n).0;
                n.insert_table_column_native(0, 0, ci, 0, true).unwrap();
                n.delete_table_column_native(0, 0, ci, 1).unwrap();
            }
            assert_eq!(child(&n), nested);
            assert_eq!(text(&n.document().sections[0].paragraphs), want);
        }
    }
}

#[test]
fn explicit_shared_side_edit_removes_only_its_two_halves_after_both_saves() {
    let mut c = load();
    apply(&mut c, 1).unwrap();
    for bytes in [
        c.export_hwp_with_adapter_snapshot().unwrap(),
        c.export_hwpx_native().unwrap(),
    ] {
        let mut n = DocumentCore::from_bytes(&bytes).unwrap();
        let before = tagged(&n);
        let nested = child(&n);
        let want = text(&n.document().sections[0].paragraphs);
        let ci = root(&n).0;
        n.set_cell_properties_native(
            0,
            0,
            ci,
            0,
            r##"{"borderRight":{"type":1,"width":5,"color":"#d00000"}}"##,
        )
        .unwrap();
        assert_eq!(tagged(&n), before - 2);
        assert_eq!(child(&n), nested);
        assert_eq!(text(&n.document().sections[0].paragraphs), want);
        let f =
            &n.document().doc_info.border_fills[root(&n).1.cells[0].border_fill_id as usize - 1];
        assert_eq!(f.borders[1].line_type, BorderLineType::Solid);
        assert_eq!(f.borders[1].color, 0xd0);
    }
}

#[test]
fn snapshot_restore_keeps_original_paint_and_captured_edit_after_text_inverse() {
    for mode in 0..6 {
        let mut c = load();
        let original = c.export_hwpx_native().unwrap();
        let before = c.save_snapshot_native();
        apply(&mut c, mode).unwrap();
        let after = c.save_snapshot_native();
        let edited = c.export_hwpx_native().unwrap();
        let ci = root(&c).0;
        c.insert_text_in_cell_native(0, 0, ci, 0, 0, 0, "X")
            .unwrap();
        c.delete_text_in_cell_native(0, 0, ci, 0, 0, 0, 1).unwrap();
        c.restore_snapshot_native(before).unwrap();
        assert_eq!(c.export_hwpx_native().unwrap(), original);
        c.restore_snapshot_native(after).unwrap();
        assert_eq!(c.export_hwpx_native().unwrap(), edited);
        owned_bands(&c);
    }
}

#[test]
fn invalid_structural_indices_reject_atomically() {
    let mut c = load();
    let before = c.export_hwpx_native().unwrap();
    let ci = root(&c).0;
    assert!(c.insert_table_row_native(0, 0, ci, 99, false).is_err());
    assert!(c.delete_table_column_native(0, 0, ci, 99).is_err());
    assert_eq!(c.export_hwpx_native().unwrap(), before);
}

#[test]
fn non_cell_frame_paint_does_not_authorize_cell_frame_rewriting() {
    use rhwp::model::{
        shape::{HorzAlign, VertAlign},
        table::VerticalAlign,
    };
    for mode in 0..5 {
        let mut c = load();
        let mut d = c.document().clone();
        let ci = root(&c).0;
        let Control::Table(t) = &mut d.sections[0].paragraphs[0].controls[ci] else {
            unreachable!()
        };
        match mode {
            0 => t.cells[0].vertical_align = VerticalAlign::Center,
            1 => t.cells[0].vertical_align = VerticalAlign::Bottom,
            4 => t.cells[0]
                .paragraphs
                .insert(0, rhwp::model::paragraph::Paragraph::new_empty()),
            _ => {
                let p = t.cells[0]
                    .paragraphs
                    .iter_mut()
                    .flat_map(|p| &mut p.controls)
                    .find_map(|ctrl| {
                        if let Control::Picture(p) = ctrl {
                            p.common.cell_border_paint.map(|_| p)
                        } else {
                            None
                        }
                    })
                    .unwrap();
                if mode == 2 {
                    p.common.horz_align = HorzAlign::Center;
                } else {
                    p.common.vert_align = VertAlign::Bottom;
                }
            }
        }
        c.set_document(d);
        let before = c.export_hwpx_native().unwrap();
        assert!(c.insert_table_row_native(0, 0, ci, 0, true).is_err());
        assert_eq!(c.export_hwpx_native().unwrap(), before);
    }
}

fn nested_table(c: &DocumentCore) -> &Table {
    root(c)
        .1
        .cells
        .iter()
        .flat_map(|c| &c.paragraphs)
        .flat_map(|p| &p.controls)
        .find_map(|c| match c {
            Control::Table(t) => Some(t.as_ref()),
            _ => None,
        })
        .unwrap()
}

#[test]
fn parent_source_padding_does_not_become_selectable_nested_cell_pictures() {
    // Independent PDF: parent stroke axes lie outside the four child cells;
    // the child contains A/B/C/D and its own borders, no image XObject.
    // The original failure produced two fully transparent pictures per cell.
    let mut c = load_other("mixed-pen");
    for saved in 0..3 {
        let child = nested_table(&c);
        assert_eq!(child.cells.len(), 4);
        assert_eq!(
            text(
                &child
                    .cells
                    .iter()
                    .flat_map(|c| c.paragraphs.clone())
                    .collect::<Vec<_>>()
            ),
            "ABCD"
        );
        assert!(
            child
                .cells
                .iter()
                .flat_map(|c| &c.paragraphs)
                .flat_map(|p| &p.controls)
                .all(|c| !matches!(c, Control::Picture(_))),
            "empty parent raster-frame crops must not intercept child-cell text clicks"
        );
        for cell in &child.cells {
            let fill = &c.document().doc_info.border_fills[cell.border_fill_id as usize - 1];
            assert!(fill.borders[..4]
                .iter()
                .all(|b| b.line_type == BorderLineType::Solid));
        }
        if saved == 0 {
            c = DocumentCore::from_bytes(&c.export_hwp_with_adapter_snapshot().unwrap()).unwrap();
        } else if saved == 1 {
            c = DocumentCore::from_bytes(&c.export_hwpx_native().unwrap()).unwrap();
        }
    }
}

#[test]
fn axis_specific_ink_is_inherited_without_cloning_child_content() {
    for mode in 0..6 {
        let mut c = load_other("mixed-pen");
        let child_before = child(&c);
        let before = text(&c.document().sections[0].paragraphs);
        apply(&mut c, mode).unwrap();
        owned_bands(&c);
        assert_eq!(child(&c), child_before);
        let t = root(&c).1;
        if mode < 4 {
            assert_eq!(text(&c.document().sections[0].paragraphs), before);
            for cell in &t.cells {
                let new = if mode < 2 {
                    cell.row == if mode == 0 { 0 } else { 1 }
                } else {
                    cell.col == if mode == 2 { 0 } else { 1 }
                };
                if new {
                    assert!(cell.paragraphs.iter().all(|p| {
                        p.text.is_empty() && p.controls.iter().all(
                        |c| matches!(c,Control::Shape(s)if s.common().cell_border_paint.is_some()))
                    }));
                }
            }
        } else {
            let got = text(&c.document().sections[0].paragraphs);
            assert!(
                got.contains("BEFORE CHILD")
                    && got.contains("AFTER CHILD")
                    && got.contains("OUTSIDE AFTER")
            );
            assert!(!got.contains("LOWER RIGHT"));
            assert_eq!(got.contains("UPPER RIGHT"), mode == 4);
            assert_eq!(got.contains("LOWER LEFT"), mode == 5);
        }
    }
}

#[test]
fn axis_specific_source_pens_survive_both_formats_and_repeated_edits() {
    let mut c = load_other("mixed-pen");
    apply(&mut c, 1).unwrap();
    for bytes in [
        c.export_hwp_with_adapter_snapshot().unwrap(),
        c.export_hwpx_native().unwrap(),
    ] {
        let mut n = DocumentCore::from_bytes(&bytes).unwrap();
        let nested = child(&n);
        let want = text(&n.document().sections[0].paragraphs);
        let mut first = None;
        for _ in 0..3 {
            for cell in &root(&n).1.cells {
                let mut halves = [0u32; 4];
                for ctrl in cell.paragraphs.iter().flat_map(|p| &p.controls) {
                    if let Control::Shape(s) = ctrl {
                        if let Some(tag) = s.common().cell_border_paint {
                            use border_paint::CellSide::*;
                            let side = match tag.side {
                                Left => 0,
                                Right => 1,
                                Top => 2,
                                Bottom => 3,
                            };
                            halves[side] = if side < 2 {
                                s.common().width
                            } else {
                                s.common().height
                            };
                            // Independent PDF operator order: horizontal paths first,
                            // then vertical paths, with opaque black commutative ink.
                            assert_eq!(s.common().z_order, if side < 2 { 2 } else { 1 });
                        }
                    }
                }
                let pens = [halves[0] + halves[1], halves[2] + halves[3]];
                // PDF declarations 0.70/0.50pt = 70/50HU, not native width buckets.
                assert!((i64::from(pens[0]) - 70).abs() <= 1);
                assert!((i64::from(pens[1]) - 50).abs() <= 1);
                assert_eq!(*first.get_or_insert(pens), pens);
            }
            let ci = root(&n).0;
            n.insert_table_column_native(0, 0, ci, 0, true).unwrap();
            n.delete_table_column_native(0, 0, ci, 1).unwrap();
        }
        assert_eq!(child(&n), nested);
        assert_eq!(text(&n.document().sections[0].paragraphs), want);
    }
}

#[test]
fn unrelated_png_is_not_consumed_by_an_ink_order_proof() {
    for effect in 0..3 {
        let mut c = load_other("mixed-pen");
        let ci = root(&c).0;
        let mut d = c.document().clone();
        let Control::Table(t) = &d.sections[0].paragraphs[0].controls[ci] else {
            unreachable!()
        };
        let mut p = t
            .cells
            .iter()
            .flat_map(|c| &c.paragraphs)
            .flat_map(|p| &p.controls)
            .find_map(|c| match c {
                Control::Picture(p) if p.common.cell_border_paint.is_some() => Some(p.clone()),
                _ => None,
            })
            .unwrap();
        p.common.cell_border_paint = None;
        p.common.cell_frame_paint = false;
        p.common.outside_cell_border_paint = None;
        p.common.z_order = 2;
        p.common.instance_id = 500001;
        if effect == 1 {
            p.image_attr.brightness = 1;
        }
        if effect == 2 {
            p.border_attr.width = 1;
        }
        let independent = serde_json::to_value(&p).unwrap();
        d.sections[0].paragraphs[0]
            .controls
            .push(Control::Picture(p));
        c.set_document(d);
        let before = c.export_hwpx_native().unwrap();
        let result = apply(&mut c, 1);
        if effect == 0 {
            result.unwrap();
            let pictures: Vec<_> = c.document().sections[0].paragraphs[0]
                .controls
                .iter()
                .filter_map(|c| match c {
                    Control::Picture(p) if p.common.instance_id == 500001 => Some(p),
                    _ => None,
                })
                .collect();
            assert_eq!(pictures.len(), 1);
            assert_eq!(serde_json::to_value(pictures[0]).unwrap(), independent);
        } else {
            assert!(
                result.is_err(),
                "sharing an image resource is not permission to move modified ink"
            );
            assert_eq!(c.export_hwpx_native().unwrap(), before);
        }
    }
}

#[test]
fn actual_cell_image_data_is_preserved_instead_of_dropping_all_cell_pictures() {
    fn images(ps: &[rhwp::model::paragraph::Paragraph], c: &DocumentCore, out: &mut Vec<Vec<u8>>) {
        for p in ps {
            for ctrl in &p.controls {
                match ctrl {
                    Control::Table(t) => {
                        for cell in &t.cells {
                            images(&cell.paragraphs, c, out);
                        }
                    }
                    Control::Picture(p) => {
                        let bytes = c
                            .document()
                            .bin_data_content
                            .iter()
                            .find(|b| b.id == p.image_attr.bin_data_id)
                            .unwrap()
                            .data
                            .load_limited(4 * 1024 * 1024)
                            .unwrap();
                        if bytes.starts_with(b"\x89PNG")
                            && bytes[16..24] == [0, 0, 0, 2, 0, 0, 0, 2]
                        {
                            out.push(bytes);
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    for key in ["nested-dash-image", "nested-periodic-image"] {
        let bytes = std::fs::read(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join(format!("pdf/issue7998/{key}.pdf")),
        )
        .unwrap();
        let c = DocumentCore::from_pdf_bytes(&bytes, &PdfImportOptions::default()).unwrap();
        let mut expected = Vec::new();
        images(&c.document().sections[0].paragraphs, &c, &mut expected);
        assert_eq!(
            expected.len(),
            1,
            "independent source declares one genuine 2x2 image"
        );
        for bytes in [
            c.export_hwp_with_adapter_snapshot().unwrap(),
            c.export_hwpx_native().unwrap(),
        ] {
            let n = DocumentCore::from_bytes(&bytes).unwrap();
            let mut actual = Vec::new();
            images(&n.document().sections[0].paragraphs, &n, &mut actual);
            assert_eq!(actual, expected);
        }
    }
}

fn parallel_source_halves(c: &DocumentCore, vertical: bool) {
    for cell in &root(c).1.cells {
        let mut seen = [false; 4];
        for control in cell.paragraphs.iter().flat_map(|p| &p.controls) {
            let Control::Shape(shape) = control else {
                continue;
            };
            let Some(tag) = shape.common().cell_border_paint else {
                continue;
            };
            use border_paint::CellSide::*;
            let side = match tag.side {
                Left => 0,
                Right => 1,
                Top => 2,
                Bottom => 3,
            };
            // Independent PDF declarations: V=0.90/0.70pt, H=0.50pt;
            // or V=0.70pt, H=0.90/0.50pt. 1pt is 100 HWPUNITs.
            let pen = if side < 2 {
                if vertical && side == 0 && cell.col == 0 {
                    90
                } else {
                    70
                }
            } else if !vertical && side == 2 && cell.row == 0 {
                90
            } else {
                50
            };
            let expected = if side == 0 || side == 2 {
                (pen + 1) / 2
            } else {
                pen / 2
            };
            let actual = if side < 2 {
                shape.common().width
            } else {
                shape.common().height
            };
            assert!(
                (i64::from(actual) - i64::from(expected)).abs() <= 1,
                "source pen {pen}HU, side {side}: observed half {actual}"
            );
            assert!(!seen[side], "one owned physical half per side");
            seen[side] = true;
        }
        assert!(seen.into_iter().all(|value| value));
    }
}

#[test]
fn parallel_line_pens_survive_structural_edits_and_both_saves() {
    for (name, vertical, modes) in [
        ("nonuniform-axis", true, [0, 1, 4]),
        ("nonuniform-horizontal", false, [2, 3, 5]),
    ] {
        for mode in modes {
            let mut c = load_other(name);
            let nested = child(&c);
            let geometry = |c: &DocumentCore| {
                nested_table(c)
                    .cells
                    .iter()
                    .map(|cell| {
                        (
                            cell.row,
                            cell.col,
                            cell.row_span,
                            cell.col_span,
                            cell.width,
                            cell.height,
                            text(&cell.paragraphs),
                            cell.paragraphs
                                .iter()
                                .map(|p| serde_json::to_value(&p.line_segs).unwrap())
                                .collect::<Vec<_>>(),
                        )
                    })
                    .collect::<Vec<_>>()
            };
            let expected_child_geometry = geometry(&c);
            let source = c.export_hwpx_native().unwrap();
            let snapshot = c.save_snapshot_native();
            apply(&mut c, mode).unwrap();
            owned_bands(&c);
            parallel_source_halves(&c, vertical);
            assert_eq!(child(&c), nested);
            let want = text(&c.document().sections[0].paragraphs);
            assert!(
                want.contains("BEFORE CHILD")
                    && want.contains("AFTER CHILD")
                    && want.contains("OUTSIDE AFTER")
            );
            if mode < 4 {
                for cell in &root(&c).1.cells {
                    let new = match mode {
                        0 => cell.row == 0,
                        1 => cell.row == 1,
                        2 => cell.col == 0,
                        _ => cell.col == 1,
                    };
                    if new {
                        assert!(cell.paragraphs.iter().all(|p| p.text.is_empty()
                            && p.controls.iter().all(|control|
                                matches!(control, Control::Shape(s) if s.common().cell_border_paint.is_some()))));
                    }
                }
            } else {
                assert!(!want.contains("LOWER RIGHT"));
                assert_eq!(want.contains("UPPER RIGHT"), vertical);
                assert_eq!(want.contains("LOWER LEFT"), !vertical);
            }
            for bytes in [
                c.export_hwp_with_adapter_snapshot().unwrap(),
                c.export_hwpx_native().unwrap(),
            ] {
                let mut n = DocumentCore::from_bytes(&bytes).unwrap();
                // HWP legitimately synthesizes raw header/cache bytes. Check
                // source content and geometry across formats, then protect the
                // complete reopened subtree during subsequent parent edits.
                assert_eq!(geometry(&n), expected_child_geometry);
                let reopened_child = child(&n);
                for _ in 0..3 {
                    owned_bands(&n);
                    parallel_source_halves(&n, vertical);
                    let ci = root(&n).0;
                    if vertical {
                        n.insert_table_row_native(0, 0, ci, 0, true).unwrap();
                        parallel_source_halves(&n, vertical);
                        n.delete_table_row_native(0, 0, ci, 1).unwrap();
                    } else {
                        n.insert_table_column_native(0, 0, ci, 0, true).unwrap();
                        parallel_source_halves(&n, vertical);
                        n.delete_table_column_native(0, 0, ci, 1).unwrap();
                    }
                    assert_eq!(text(&n.document().sections[0].paragraphs), want);
                    assert_eq!(child(&n), reopened_child);
                }
            }
            c.restore_snapshot_native(snapshot).unwrap();
            assert_eq!(c.export_hwpx_native().unwrap(), source);
        }
    }
}

#[test]
fn within_cell_side_pen_changes_reject_atomically() {
    for source in ["within-cell-vertical", "within-cell-horizontal"] {
        for mode in 0..6 {
            let mut c = load_other(source);
            let before = c.export_hwpx_native().unwrap();
            assert!(apply(&mut c, mode).is_err());
            assert_eq!(c.export_hwpx_native().unwrap(), before);
        }
    }
}

fn conflict_physical_pens(c: &DocumentCore, vertical: bool, lines: &[u32]) {
    owned_bands(c);
    for cell in &root(c).1.cells {
        let mut seen = [false; 4];
        for control in cell.paragraphs.iter().flat_map(|p| &p.controls) {
            let Control::Shape(shape) = control else {
                continue;
            };
            let Some(tag) = shape.common().cell_border_paint else {
                continue;
            };
            use border_paint::CellSide::*;
            let side = match tag.side {
                Left => 0,
                Right => 1,
                Top => 2,
                Bottom => 3,
            };
            let pen = if vertical {
                if side < 2 {
                    lines[usize::from(cell.col) + side]
                } else {
                    50
                }
            } else if side >= 2 {
                lines[usize::from(cell.row) + side - 2]
            } else {
                70
            };
            let want = if side == 0 || side == 2 {
                pen.div_ceil(2)
            } else {
                pen / 2
            };
            let got = if side < 2 {
                shape.common().width
            } else {
                shape.common().height
            };
            // PDF operator widths, subject only to the existing one-HU crop
            // projection uncertainty. This is not an output pixel coordinate.
            assert!((i64::from(got) - i64::from(want)).abs() <= 1);
            assert!(!seen[side]);
            seen[side] = true;
        }
        assert!(seen.into_iter().all(|v| v));
    }
}

#[test]
fn conflicting_axis_inherits_actual_template_and_preserves_losing_style_in_both_saves() {
    // PDF declares .90/.70pt vertical pens or .90/.50pt horizontal pens.
    // Independent native BorderFill .4/.2mm Hancom Print confirms the wider
    // shared edge, then the thinner edge after deleting the original neighbour.
    for vertical in [true, false] {
        for mode in 0..6 {
            let mut c = load_other(if vertical {
                "nonuniform-axis"
            } else {
                "nonuniform-horizontal"
            });
            let ci = root(&c).0;
            let original = c.export_hwpx_native().unwrap();
            let snapshot = c.save_snapshot_native();
            let child_before = child(&c);
            let source_text: Vec<_> = root(&c)
                .1
                .cells
                .iter()
                .map(|c| text(&c.paragraphs))
                .collect();
            let low = if vertical { 70 } else { 50 };
            let mut lines = if mode < 2 || mode == 4 || mode == 5 {
                if vertical {
                    c.insert_table_column_native(
                        0,
                        0,
                        ci,
                        u16::from(mode == 5),
                        mode == 1 || mode == 5,
                    )
                } else {
                    c.insert_table_row_native(
                        0,
                        0,
                        ci,
                        u16::from(mode == 5),
                        mode == 1 || mode == 5,
                    )
                }
                .unwrap();
                if mode == 1 || mode == 5 {
                    vec![90, low, low, low]
                } else {
                    vec![90, 90, low, low]
                }
            } else {
                let index = u16::from(mode == 3);
                if vertical {
                    c.delete_table_column_native(0, 0, ci, index)
                } else {
                    c.delete_table_row_native(0, 0, ci, index)
                }
                .unwrap();
                if mode == 2 {
                    vec![low, low]
                } else {
                    vec![90, low]
                }
            };
            if mode == 4 {
                if vertical {
                    c.delete_table_column_native(0, 0, ci, 1)
                } else {
                    c.delete_table_row_native(0, 0, ci, 1)
                }
                .unwrap();
                lines = vec![90, low, low];
            }
            let mut expected = std::collections::BTreeMap::new();
            for r in 0..2u16 {
                for col in 0..2u16 {
                    let index = if vertical { col } else { r };
                    let at = match mode {
                        0 => Some(index + 1),
                        1 => Some(index + u16::from(index >= 1)),
                        2 => (index > 0).then_some(index.saturating_sub(1)),
                        3 => (index == 0).then_some(0),
                        5 => Some(index),
                        _ => (index > 0).then_some(1),
                    };
                    if let Some(at) = at {
                        expected.insert(
                            if vertical { (r, at) } else { (at, col) },
                            source_text[usize::from(r) * 2 + usize::from(col)].clone(),
                        );
                    }
                }
            }
            conflict_physical_pens(&c, vertical, &lines);
            if mode < 2 {
                assert_eq!(child(&c), child_before);
                let new_index = u16::from(mode == 1);
                for cell in &root(&c).1.cells {
                    if (if vertical { cell.col } else { cell.row }) == new_index {
                        assert!(
                            text(&cell.paragraphs).is_empty(),
                            "new cells never clone source content"
                        );
                        assert!(!cell
                            .paragraphs
                            .iter()
                            .flat_map(|p| &p.controls)
                            .any(|c| matches!(c, Control::Table(_))));
                    }
                }
            }
            for bytes in [
                c.export_hwp_with_adapter_snapshot().unwrap(),
                c.export_hwpx_native().unwrap(),
            ] {
                let mut reopened = DocumentCore::from_bytes(&bytes).unwrap();
                conflict_physical_pens(&reopened, vertical, &lines);
                for cell in &root(&reopened).1.cells {
                    assert_eq!(
                        text(&cell.paragraphs),
                        expected
                            .get(&(cell.row, cell.col))
                            .cloned()
                            .unwrap_or_default()
                    );
                }
                if mode == 0 {
                    let meta = border_paint::encode(reopened.document()).unwrap().unwrap();
                    assert_eq!(&meta[..8], b"RBPO\0\0\0\x06");
                    let first = root(&reopened)
                        .1
                        .cells
                        .iter()
                        .find(|c| c.row == 0 && c.col == 0)
                        .unwrap();
                    let losing = first
                        .paragraphs
                        .iter()
                        .flat_map(|p| &p.controls)
                        .find_map(|c| match c {
                            Control::Shape(s) => {
                                s.common().cell_border_paint.and_then(|t| t.cell_pen)
                            }
                            _ => None,
                        })
                        .expect("the new cell retains its own thinner right/bottom pen");
                    assert!((i64::from(losing) - i64::from(low)).abs() <= 1);
                    let rci = root(&reopened).0;
                    if vertical {
                        reopened.delete_table_column_native(0, 0, rci, 1)
                    } else {
                        reopened.delete_table_row_native(0, 0, rci, 1)
                    }
                    .unwrap();
                    conflict_physical_pens(&reopened, vertical, &[90, low, low]);
                    for cell in &root(&reopened).1.cells {
                        let at = if vertical { cell.col } else { cell.row };
                        let content = text(&cell.paragraphs);
                        if at == 0 {
                            assert!(content.is_empty());
                        } else {
                            let index = if vertical {
                                usize::from(cell.row) * 2 + 1
                            } else {
                                2 + usize::from(cell.col)
                            };
                            assert_eq!(
                                content, source_text[index],
                                "only the explicitly deleted source cells disappear"
                            );
                        }
                    }
                }
            }
            c.restore_snapshot_native(snapshot).unwrap();
            assert_eq!(c.export_hwpx_native().unwrap(), original);
        }
    }
}

#[test]
fn invalid_losing_pen_sidecar_fails_closed_without_changing_visible_geometry() {
    let mut c = load_other("nonuniform-axis");
    let ci = root(&c).0;
    c.insert_table_column_native(0, 0, ci, 0, false).unwrap();
    let bytes = border_paint::encode(c.document()).unwrap().unwrap();
    let mut at = 12;
    let mut pen_at = None;
    for _ in 0..u32::from_le_bytes(bytes[8..12].try_into().unwrap()) {
        let extra = if bytes[at + 28] & 0x80 != 0 { 32 } else { 0 };
        let end = at + 65 + extra;
        if u32::from_le_bytes(bytes[end..end + 4].try_into().unwrap()) != 0 {
            pen_at = Some(end);
        }
        at = end + 4;
    }
    assert_eq!(at, bytes.len());
    for invalid in [1, u32::MAX] {
        let mut data = bytes.clone();
        let pos = pen_at.unwrap();
        data[pos..pos + 4].copy_from_slice(&invalid.to_le_bytes());
        let mut doc = c.document().clone();
        fn clear(ps: &mut [rhwp::model::paragraph::Paragraph]) {
            for p in ps {
                for control in &mut p.controls {
                    match control {
                        Control::Shape(s) => {
                            s.common_mut().cell_border_paint = None;
                            s.common_mut().cell_frame_paint = false;
                            s.common_mut().outside_cell_border_paint = None;
                        }
                        Control::Picture(p) => {
                            p.common.cell_border_paint = None;
                            p.common.cell_frame_paint = false;
                            p.common.outside_cell_border_paint = None;
                        }
                        Control::Table(t) => {
                            for c in &mut t.cells {
                                clear(&mut c.paragraphs);
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        clear(&mut doc.sections[0].paragraphs);
        let geometry_before = serde_json::to_value(&doc.sections[0].paragraphs).unwrap();
        border_paint::decode(&mut doc, &data);
        assert!(border_paint::encode(&doc).unwrap().is_none());
        assert_eq!(
            serde_json::to_value(&doc.sections[0].paragraphs).unwrap(),
            geometry_before
        );
    }
}

type IntervalPens = std::collections::BTreeMap<(u16, u16), [u32; 4]>;
fn interval_oracle(kind: &str) -> IntervalPens {
    let mut p = IntervalPens::new();
    for r in 0..2 {
        for c in 0..2 {
            p.insert((r, c), [70, 70, 50, 50]);
        }
    }
    match kind {
        "v-outer" => p.get_mut(&(1, 0)).unwrap()[0] = 90,
        "h-outer" => p.get_mut(&(0, 0)).unwrap()[2] = 90,
        "v-shared" => {
            p.get_mut(&(0, 0)).unwrap()[1] = 90;
            p.get_mut(&(0, 1)).unwrap()[0] = 90;
        }
        _ => {
            p.get_mut(&(0, 1)).unwrap()[3] = 90;
            p.get_mut(&(1, 1)).unwrap()[2] = 90;
        }
    }
    p
}
fn interval_expected(p: &IntervalPens, op: &str) -> IntervalPens {
    let mut q = IntervalPens::new();
    for (&(r, c), &a) in p {
        match op {
            "row-before" => {
                q.insert((r + 1, c), a);
                if r == 0 {
                    q.insert((0, c), a);
                }
            }
            "col-before" => {
                q.insert((r, c + 1), a);
                if c == 0 {
                    q.insert((r, 0), a);
                }
            }
            "delete-row" => {
                if r > 0 {
                    q.insert((r - 1, c), a);
                }
            }
            "delete-col" => {
                if c > 0 {
                    q.insert((r, c - 1), a);
                }
            }
            "append-row" => {
                q.insert((r, c), a);
                if r == 1 {
                    q.insert((2, c), a);
                }
            }
            _ => {
                q.insert((r, c), a);
                if c == 1 {
                    q.insert((r, 2), a);
                }
            }
        }
    }
    q
}
fn interval_apply(c: &mut DocumentCore, op: &str) {
    let ci = root(c).0;
    match op {
        "row-before" => c.insert_table_row_native(0, 0, ci, 0, false),
        "col-before" => c.insert_table_column_native(0, 0, ci, 0, false),
        "delete-row" => c.delete_table_row_native(0, 0, ci, 0),
        "delete-col" => c.delete_table_column_native(0, 0, ci, 0),
        "append-row" => c.insert_table_row_native(0, 0, ci, 1, true),
        _ => c.insert_table_column_native(0, 0, ci, 1, true),
    }
    .unwrap();
}
fn interval_check(c: &DocumentCore, p: &IntervalPens) {
    owned_bands(c);
    let t = root(c).1;
    assert_eq!(t.cells.len(), p.len());
    let mut hidden = 0;
    for cell in &t.cells {
        let a = p[&(cell.row, cell.col)];
        let mut want = a;
        if cell.col > 0 {
            want[0] = want[0].max(p[&(cell.row, cell.col - 1)][1]);
        }
        if cell.col + 1 < t.col_count {
            want[1] = want[1].max(p[&(cell.row, cell.col + 1)][0]);
        }
        if cell.row > 0 {
            want[2] = want[2].max(p[&(cell.row - 1, cell.col)][3]);
        }
        if cell.row + 1 < t.row_count {
            want[3] = want[3].max(p[&(cell.row + 1, cell.col)][2]);
        }
        let mut seen = [false; 4];
        for control in cell.paragraphs.iter().flat_map(|p| &p.controls) {
            if let Control::Shape(s) = control {
                if let Some(tag) = s.common().cell_border_paint {
                    use border_paint::CellSide::*;
                    let side = match tag.side {
                        Left => 0,
                        Right => 1,
                        Top => 2,
                        Bottom => 3,
                    };
                    let want_half = if side == 0 || side == 2 {
                        want[side].div_ceil(2)
                    } else {
                        want[side] / 2
                    };
                    let got = if side < 2 {
                        s.common().width
                    } else {
                        s.common().height
                    };
                    assert!(
                        (got as i64 - want_half as i64).abs() <= 1,
                        "cell {:?} side {side}: {got} vs {want_half}",
                        (cell.row, cell.col)
                    );
                    assert!(!seen[side]);
                    seen[side] = true;
                    if a[side] < want[side] {
                        hidden += 1;
                        let own = tag.cell_pen.expect("losing cell pen must survive");
                        assert!((own as i64 - a[side] as i64).abs() <= 1);
                    }
                }
            }
        }
        assert!(seen.into_iter().all(|x| x));
    }
    let meta = border_paint::encode(c.document()).unwrap().unwrap();
    assert_eq!(
        u32::from_le_bytes(meta[8..12].try_into().unwrap()) as usize,
        4 * t.cells.len() + 2 * usize::from(t.row_count + t.col_count)
    );
    if hidden > 0 {
        assert_eq!(&meta[..8], b"RBPO\0\0\0\x06");
    }
}

fn interval_expected_texts(
    c: &DocumentCore,
    op: &str,
) -> std::collections::BTreeMap<(u16, u16), String> {
    let mut out = std::collections::BTreeMap::new();
    for cell in &root(c).1.cells {
        let (r, col) = (cell.row, cell.col);
        let at = match op {
            "row-before" => Some((r + 1, col)),
            "col-before" => Some((r, col + 1)),
            "delete-row" => {
                if r == 0 {
                    None
                } else {
                    Some((r - 1, col))
                }
            }
            "delete-col" => {
                if col == 0 {
                    None
                } else {
                    Some((r, col - 1))
                }
            }
            _ => Some((r, col)),
        };
        if let Some(at) = at {
            out.insert(at, text(&cell.paragraphs));
        }
    }
    out
}
fn interval_check_texts(
    c: &DocumentCore,
    expected: &std::collections::BTreeMap<(u16, u16), String>,
) {
    for cell in &root(c).1.cells {
        assert_eq!(
            text(&cell.paragraphs),
            expected
                .get(&(cell.row, cell.col))
                .cloned()
                .unwrap_or_default()
        );
    }
    let all = text(&c.document().sections[0].paragraphs);
    assert_eq!(all.matches("OUTSIDE ABOVE").count(), 1);
    assert_eq!(all.matches("OUTSIDE AFTER").count(), 1);
    // Four zero margins exist in the HWP LIST_HEADER. Keep that presence
    // when crossing HWP -> IR -> HWPX; independent Hancom Print otherwise
    // loses the above-table text even though rhwp still paints it.
    let mut outside = 0;
    for p in &c.document().sections[0].paragraphs {
        for ctrl in &p.controls {
            if let Control::Shape(shape) = ctrl {
                if let Some(tb) = shape.drawing().and_then(|d| d.text_box.as_ref()) {
                    if tb.paragraphs.iter().any(|p| {
                        p.text.contains("OUTSIDE ABOVE") || p.text.contains("OUTSIDE AFTER")
                    }) {
                        assert!(tb.text_margin_explicit);
                        assert_eq!(
                            [
                                tb.margin_left,
                                tb.margin_right,
                                tb.margin_top,
                                tb.margin_bottom
                            ],
                            [0; 4]
                        );
                        outside += 1;
                    }
                }
            }
        }
    }
    assert_eq!(outside, 2);
}

#[test]
fn cell_interval_pens_survive_insertion_deletion_saves_and_repeated_edits() {
    // Independent PDF operators declare each of the four original cells' sides.
    // Wider same-colour shared ink follows the separately printed native
    // BorderFill contract; inherited cell content is never copied into new cells.
    for (kind, source, ops) in [
        (
            "v-outer",
            "nonuniform-interval",
            ["row-before", "col-before", "delete-row", "append-col"],
        ),
        (
            "h-outer",
            "horizontal-interval",
            ["row-before", "col-before", "delete-col", "append-row"],
        ),
        (
            "v-shared",
            "shared-vertical-interval",
            ["row-before", "col-before", "delete-row", "delete-col"],
        ),
        (
            "h-shared",
            "shared-horizontal-interval",
            ["row-before", "col-before", "delete-row", "delete-col"],
        ),
    ] {
        for op in ops {
            let mut c = load_other(source);
            let source_child = child(&c);
            let expected_text = interval_expected_texts(&c, op);
            let source_hwpx = c.export_hwpx_native().unwrap();
            let snapshot = c.save_snapshot_native();
            let expected = interval_expected(&interval_oracle(kind), op);
            interval_apply(&mut c, op);
            interval_check(&c, &expected);
            interval_check_texts(&c, &expected_text);
            if !op.starts_with("delete-") {
                assert_eq!(child(&c), source_child);
            }
            for bytes in [
                c.export_hwp_with_adapter_snapshot().unwrap(),
                c.export_hwpx_native().unwrap(),
            ] {
                let mut reopened = DocumentCore::from_bytes(&bytes).unwrap();
                interval_check(&reopened, &expected);
                interval_check_texts(&reopened, &expected_text);
                let child_before = if op.starts_with("delete-") {
                    None
                } else {
                    Some(child(&reopened))
                };
                let ci = root(&reopened).0;
                for _ in 0..2 {
                    reopened
                        .insert_table_column_native(0, 0, ci, 0, false)
                        .unwrap();
                    reopened.delete_table_column_native(0, 0, ci, 0).unwrap();
                    interval_check(&reopened, &expected);
                    reopened
                        .insert_table_row_native(0, 0, ci, 0, false)
                        .unwrap();
                    reopened.delete_table_row_native(0, 0, ci, 0).unwrap();
                    interval_check(&reopened, &expected);
                    interval_check_texts(&reopened, &expected_text);
                    if let Some(before) = &child_before {
                        assert_eq!(child(&reopened), *before);
                    }
                }
            }
            c.restore_snapshot_native(snapshot).unwrap();
            assert_eq!(c.export_hwpx_native().unwrap(), source_hwpx);
        }
    }
}

#[test]
fn saved_interval_conflict_recovers_the_original_cells_own_outer_pen() {
    for (kind, source, op, column) in [
        ("v-shared", "shared-vertical-interval", "col-before", true),
        (
            "h-shared",
            "shared-horizontal-interval",
            "row-before",
            false,
        ),
    ] {
        let mut c = load_other(source);
        let original_text = interval_expected_texts(&c, "unchanged");
        let own = interval_oracle(kind);
        interval_apply(&mut c, op);
        for bytes in [
            c.export_hwp_with_adapter_snapshot().unwrap(),
            c.export_hwpx_native().unwrap(),
        ] {
            let mut n = DocumentCore::from_bytes(&bytes).unwrap();
            let before = n.save_snapshot_native();
            let edited = n.export_hwpx_native().unwrap();
            let ci = root(&n).0;
            if column {
                n.delete_table_column_native(0, 0, ci, 0)
            } else {
                n.delete_table_row_native(0, 0, ci, 0)
            }
            .unwrap();
            interval_check(&n, &own);
            interval_check_texts(&n, &original_text);
            assert_eq!(nested_table(&n).cells.len(), 4);
            n.restore_snapshot_native(before).unwrap();
            assert_eq!(n.export_hwpx_native().unwrap(), edited);
        }
    }
}

fn topology_edit(c: &mut DocumentCore, mode: usize) -> Result<String, rhwp::error::HwpError> {
    let ci = root(c).0;
    match mode {
        0 => c.merge_table_cells_native(0, 0, ci, 0, 0, 0, 1),
        1 => c.merge_table_cells_native(0, 0, ci, 0, 0, 1, 0),
        2 => {
            c.merge_table_cells_native(0, 0, ci, 0, 0, 0, 1)?;
            c.split_table_cell_native(0, 0, ci, 0, 0)
        }
        3 => c.split_table_cell_into_native(0, 0, ci, 0, 0, 2, 2, false, true),
        _ => c.split_table_cells_in_range_native(0, 0, ci, 0, 0, 1, 1, 2, 2, false),
    }
}

/// 합치거나 나눈 표의 띠: 셀마다 네 변 띠, 바깥 변마다 쪽 쪽 띠 하나.
fn topology_bands(c: &DocumentCore, label: &str) {
    let t = root(c).1;
    let mut outside = 0;
    for cell in &t.cells {
        let fill = &c.document().doc_info.border_fills[cell.border_fill_id as usize - 1];
        assert!(fill.borders[..4]
            .iter()
            .all(|b| b.line_type == BorderLineType::None));
        assert_eq!(
            cell.paragraphs
                .iter()
                .flat_map(|p| &p.controls)
                .filter(|ctrl| matches!(ctrl, Control::Shape(s) if s.common().cell_border_paint.is_some()))
                .count(),
            4,
            "{label}: cell ({}, {}) span ({}, {})",
            cell.row,
            cell.col,
            cell.row_span,
            cell.col_span
        );
        outside += usize::from(cell.col == 0)
            + usize::from(cell.row == 0)
            + usize::from(cell.col + cell.col_span == t.col_count)
            + usize::from(cell.row + cell.row_span == t.row_count);
    }
    assert_eq!(tagged(c), 4 * t.cells.len() + outside, "{label}");
}

/// 기본 테두리로 바꿀 수 없는 굵기(띠)의 PDF 표도 한컴처럼 합치고 나누고 너비를 같게 맞춘다. 띠는 바뀐
/// 셀 상자에 맞춰 다시 그리고, 원래 경계선 위의 띠는 굵기를 지키며, 글은 그대로이고 두 형식 저장에도 남는다.
#[test]
fn retained_merge_split_and_equalize_redraw_owned_bands_in_both_saves() {
    let source = load();
    let hwp = source.export_hwp_with_adapter_snapshot().unwrap();
    let hwpx = source.export_hwpx_native().unwrap();
    for source in [None, Some(hwp.as_slice()), Some(hwpx.as_slice())] {
        for mode in 0..7 {
            let mut c = source.map_or_else(load, |b| DocumentCore::from_bytes(b).unwrap());
            let want = text(&c.document().sections[0].paragraphs);
            let cells_before = root(&c).1.cells.len();
            if mode == 6 {
                // 표 전체를 합치면 한컴처럼 격자도 한 칸이 된다.
                let ci = root(&c).0;
                c.merge_table_cells_native(0, 0, ci, 0, 0, 1, 1)
            } else if mode == 5 {
                let ci = root(&c).0;
                c.equalize_table_cell_sizes_native(
                    0,
                    0,
                    ci,
                    (0, 0, 1, 1),
                    rhwp::model::table::CellSizeAxis::Width,
                )
            } else {
                topology_edit(&mut c, mode)
            }
            .unwrap_or_else(|e| panic!("mode {mode}: {e}"));
            topology_bands(&c, &format!("mode {mode} edited"));
            if mode == 5 {
                // 경계 그림을 한 번 띠로 바꾼 뒤 같은 명령은 새 그림이나 편집을 만들지 않는다.
                let before = c.export_hwpx_native().unwrap();
                let ci = root(&c).0;
                let repeated = c
                    .equalize_table_cell_sizes_native(
                        0,
                        0,
                        ci,
                        (0, 0, 1, 1),
                        rhwp::model::table::CellSizeAxis::Width,
                    )
                    .unwrap();
                assert_eq!(
                    serde_json::from_str::<serde_json::Value>(&repeated).unwrap()["changed"],
                    false
                );
                assert_eq!(c.export_hwpx_native().unwrap(), before);
            }
            let cells = root(&c).1.cells.len();
            match mode {
                6 => {
                    assert_eq!(cells, 1, "mode {mode}");
                    let t = root(&c).1;
                    assert_eq!((t.row_count, t.col_count), (1, 1), "mode {mode}");
                    assert_eq!((t.cells[0].row_span, t.cells[0].col_span), (1, 1));
                }
                0 | 1 => assert_eq!(cells, cells_before - 1, "mode {mode}"),
                2 | 5 => assert_eq!(cells, cells_before, "mode {mode}"),
                _ => assert!(cells > cells_before, "mode {mode}"),
            }
            // 합친 칸은 문단을 첫 칸으로 모으므로 글의 차례만 바뀐다.
            let sorted = |s: String| {
                let mut v: Vec<char> = s.chars().collect();
                v.sort_unstable();
                v
            };
            assert_eq!(
                sorted(text(&c.document().sections[0].paragraphs)),
                sorted(want.clone()),
                "mode {mode}"
            );
            for bytes in [
                c.export_hwp_with_adapter_snapshot().unwrap(),
                c.export_hwpx_native().unwrap(),
            ] {
                let reopened = DocumentCore::from_bytes(&bytes).unwrap();
                topology_bands(&reopened, &format!("mode {mode} reopened"));
                assert_eq!(root(&reopened).1.cells.len(), cells, "mode {mode}");
            }
        }
    }
}

#[test]
fn one_by_one_retained_split_remains_a_noop() {
    for range in [false, true] {
        let mut c = load();
        let ci = root(&c).0;
        let before = c.export_hwpx_native().unwrap();
        let render = c.render_page_svg_native(0).unwrap();
        if range {
            c.split_table_cells_in_range_native(0, 0, ci, 0, 0, 1, 1, 1, 1, false)
                .unwrap();
        } else {
            c.split_table_cell_into_native(0, 0, ci, 0, 0, 1, 1, false, true)
                .unwrap();
        }
        assert_eq!(c.export_hwpx_native().unwrap(), before);
        assert_eq!(c.render_page_svg_native(0).unwrap(), render);
    }
}

fn load_native_topology(name: &str) -> DocumentCore {
    DocumentCore::from_pdf_bytes(
        &std::fs::read(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join(format!("pdf/issue7998/cell-regions/{name}.pdf")),
        )
        .unwrap(),
        &PdfImportOptions::default(),
    )
    .unwrap()
}

fn assert_native_merged_paragraphs(c: &DocumentCore, row: u16, col: u16, want: [&str; 2]) {
    use rhwp::renderer::render_tree::{BoundingBox, RenderNode, RenderNodeType};
    fn collect(n: &RenderNode, ci: usize, cell: usize, out: &mut [Vec<(String, BoundingBox)>; 2]) {
        if let RenderNodeType::TextRun(t) = &n.node_type {
            if n.visible && !n.editor_only && !t.text.is_empty() {
                if let Some(path) = t.cell_context.as_ref().map(|c| c.path.as_slice()) {
                    if path.len() == 1
                        && path[0].control_index == ci
                        && path[0].cell_index == cell
                        && path[0].cell_para_index < 2
                    {
                        out[path[0].cell_para_index].push((t.text.clone(), n.bbox));
                    }
                }
            }
        }
        for child in &n.children {
            collect(child, ci, cell, out);
        }
    }
    let (ci, table) = root(c);
    assert_eq!(table.cells.len(), 2);
    let cell = table
        .cells
        .iter()
        .position(|c| c.row == row && c.col == col)
        .unwrap();
    assert_eq!(table.cells[cell].paragraphs.len(), 2);
    let tree = c.build_page_render_tree(0).unwrap();
    fn cell_box(n: &RenderNode, ci: usize, cell: usize) -> Option<BoundingBox> {
        if matches!(&n.node_type, RenderNodeType::Table(t) if t.control_index == Some(ci) && t.cell_context.is_none())
        {
            return n.children.iter().find_map(|n| match &n.node_type {
                RenderNodeType::TableCell(t) if t.model_cell_index == Some(cell as u32) => {
                    Some(n.bbox)
                }
                _ => None,
            });
        }
        n.children.iter().find_map(|n| cell_box(n, ci, cell))
    }
    let frame = cell_box(&tree.root, ci, cell).unwrap();
    let mut runs = [vec![], vec![]];
    collect(&tree.root, ci, cell, &mut runs);
    for (found, expected) in runs.iter().zip(want) {
        assert_eq!(
            found.iter().map(|r| r.0.as_str()).collect::<String>(),
            expected,
            "text and final cell/paragraph ownership"
        );
    }
    for (_, bounds) in runs.iter().flatten() {
        assert!(
            bounds.x >= frame.x - 0.01 && bounds.x + bounds.width <= frame.x + frame.width + 0.01
        );
        assert!(
            bounds.y >= frame.y - 0.01 && bounds.y + bounds.height <= frame.y + frame.height + 0.01,
            "merged text belongs inside its cell, not a visually masked overflow"
        );
    }
    let end = runs[0]
        .iter()
        .map(|r| r.1.y + r.1.height)
        .fold(f64::NEG_INFINITY, f64::max);
    let start = runs[1].iter().map(|r| r.1.y).fold(f64::INFINITY, f64::min);
    assert!(
        end <= start + 0.01,
        "successive merged paragraphs must not overlap: {end} > {start}"
    );
}

#[test]
fn native_merges_rebase_separate_cell_line_origins_and_keep_text_after_both_saves() {
    // The independent Hancom Print has two successive paragraphs, not two runs
    // at the same source-cell origin. No absolute glyph coordinate is pinned.
    for (name, row, col, er, ec, want) in [
        ("colspan", 1, 0, 1, 1, ["LOWER LEFT", "LOWER RIGHT"]),
        ("rowspan", 0, 1, 1, 1, ["UPPER RIGHT", "LOWER RIGHT"]),
    ] {
        let mut c = load_native_topology(name);
        let ci = root(&c).0;
        let all_text = text(&c.document().sections[0].paragraphs);
        c.merge_table_cells_native(0, 0, ci, row, col, er, ec)
            .unwrap();
        assert_eq!(text(&c.document().sections[0].paragraphs), all_text);
        assert_native_merged_paragraphs(&c, row, col, want);
        for bytes in [
            c.export_hwp_with_adapter_snapshot().unwrap(),
            c.export_hwpx_native().unwrap(),
        ] {
            let reopened = DocumentCore::from_bytes(&bytes).unwrap();
            assert_eq!(text(&reopened.document().sections[0].paragraphs), all_text);
            assert_eq!(
                (root(&reopened).1.row_count, root(&reopened).1.col_count),
                (2, 2)
            );
            assert_native_merged_paragraphs(&reopened, row, col, want);
        }
    }
}

const ROW_GRID: &str = "META-INF/rhwp-table-row-grids.json";
fn merged_native() -> DocumentCore {
    let mut c = load_native_topology("rowspan");
    let ci = root(&c).0;
    c.merge_table_cells_native(0, 0, ci, 0, 1, 1, 1).unwrap();
    c
}
fn zip_part(bytes: &[u8], name: &str) -> Vec<u8> {
    use std::io::Read;
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut b = vec![];
    z.by_name(name).unwrap().read_to_end(&mut b).unwrap();
    b
}
fn change_part(bytes: &[u8], name: &str, replace: Option<&[u8]>) -> Vec<u8> {
    use std::io::{Read, Write};
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut target = zip::ZipWriter::new(std::io::Cursor::new(vec![]));
    for i in 0..z.len() {
        let mut p = z.by_index(i).unwrap();
        let n = p.name().unwrap().into_owned();
        if n == name && replace.is_none() {
            continue;
        }
        target
            .start_file(
                &n,
                zip::write::SimpleFileOptions::default().compression_method(p.compression()),
            )
            .unwrap();
        let mut b = vec![];
        p.read_to_end(&mut b).unwrap();
        target
            .write_all(if n == name { replace.unwrap() } else { &b })
            .unwrap();
    }
    target.finish().unwrap().into_inner()
}
fn table_topology(c: &DocumentCore) -> serde_json::Value {
    let t = root(c).1;
    serde_json::json!({"rows":t.row_count,"cols":t.col_count,"cells":t.cells.iter().map(|c|(c.row,c.col,c.row_span,c.col_span,c.width,c.height)).collect::<Vec<_>>()})
}
fn assert_xml_rows(bytes: &[u8], count: usize) {
    let part = zip_part(bytes, "Contents/section0.xml");
    let x = roxmltree::Document::parse(std::str::from_utf8(&part).unwrap()).unwrap();
    let t = x
        .descendants()
        .find(|n| n.has_tag_name(("http://www.hancom.co.kr/hwpml/2011/paragraph", "tbl")))
        .unwrap();
    assert_eq!(
        t.attribute("rowCnt").unwrap().parse::<usize>().unwrap(),
        count
    );
    let rows: Vec<_> = t
        .children()
        .filter(|n| n.is_element() && n.tag_name().name() == "tr")
        .collect();
    assert_eq!(rows.len(), count);
    assert!(
        rows.iter().all(|r| r
            .children()
            .any(|c| c.is_element() && c.tag_name().name() == "tc")),
        "HWPX must not contain the all-covered empty row rejected by Hancom"
    );
}
#[test]
fn hwpx_projects_redundant_rows_and_restores_the_original_split_grid() {
    let c = merged_native();
    let before = table_topology(&c);
    let text_before = text(&c.document().sections[0].paragraphs);
    let bytes = c.export_hwpx_native().unwrap();
    assert_xml_rows(&bytes, 1);
    assert_eq!(table_topology(&c), before);
    let mut restored = DocumentCore::from_bytes(&bytes).unwrap();
    assert_eq!(table_topology(&restored), before);
    assert_eq!(
        text(&restored.document().sections[0].paragraphs),
        text_before
    );
    let ci = root(&restored).0;
    restored.split_table_cell_native(0, 0, ci, 0, 1).unwrap();
    assert_eq!(root(&restored).1.row_count, 2);
    assert_eq!(root(&restored).1.cells.len(), 3);
    assert_eq!(
        text(&restored.document().sections[0].paragraphs),
        text_before
    );
    let plain = DocumentCore::from_bytes(&change_part(&bytes, ROW_GRID, None)).unwrap();
    assert_eq!(root(&plain).1.row_count, 1);
    assert_eq!(root(&plain).1.cells.len(), 2);
    assert_eq!(text(&plain.document().sections[0].paragraphs), text_before);
    assert_eq!(
        root(&plain)
            .1
            .cells
            .iter()
            .map(|c| (c.width, c.height))
            .collect::<Vec<_>>(),
        root(&c)
            .1
            .cells
            .iter()
            .map(|c| (c.width, c.height))
            .collect::<Vec<_>>()
    );
}
#[test]
fn projected_later_row_origins_roundtrip_after_structure_edit() {
    let mut c = merged_native();
    let ci = root(&c).0;
    c.insert_table_row_native(0, 0, ci, 1, true).unwrap();
    let before = table_topology(&c);
    assert_eq!(root(&c).1.row_count, 3);
    let bytes = c.export_hwpx_native().unwrap();
    assert_xml_rows(&bytes, 2);
    let restored = DocumentCore::from_bytes(&bytes).unwrap();
    assert_eq!(table_topology(&restored), before);
}
#[test]
fn stale_or_malformed_row_grid_records_do_not_override_standard_cells() {
    let c = merged_native();
    let bytes = c.export_hwpx_native().unwrap();
    let original: serde_json::Value = serde_json::from_slice(&zip_part(&bytes, ROW_GRID)).unwrap();
    let mut variants = vec![];
    let mut stale = original.clone();
    stale["records"][0]["fingerprint"][0] =
        serde_json::json!((original["records"][0]["fingerprint"][0].as_u64().unwrap() + 1) % 256);
    variants.push(stale);
    for boundaries in [
        serde_json::json!([0, 2, 1]),
        serde_json::json!([1, 2]),
        serde_json::json!([0, 0]),
    ] {
        let mut v = original.clone();
        v["records"][0]["boundaries"] = boundaries;
        variants.push(v);
    }
    let mut duplicate = original.clone();
    let r = duplicate["records"][0].clone();
    duplicate["records"].as_array_mut().unwrap().push(r);
    variants.push(duplicate);
    for v in variants {
        let changed = change_part(&bytes, ROW_GRID, Some(&serde_json::to_vec(&v).unwrap()));
        let d = DocumentCore::from_bytes(&changed).unwrap();
        assert_eq!(root(&d).1.row_count, 1);
        assert_eq!(root(&d).1.cells.len(), 2);
        assert_eq!(
            text(&d.document().sections[0].paragraphs),
            text(&c.document().sections[0].paragraphs)
        );
    }
}
#[test]
fn row_grid_sidecar_is_not_reported_as_content_loss() {
    let saved = merged_native().export_hwpx_native_with_report().unwrap();
    assert!(!zip_part(saved.bytes(), ROW_GRID).is_empty());
    // 잠재 행 격자는 한컴이 실제 칸 경계로 같게 그리는 내부 왕복 기록이다.
    assert!(
        saved.content_loss().losses().iter().all(|l| l
            .path
            .starts_with("정밀 문자 획")
            || l.path.starts_with("글상자 텍스트 클립")),
        "{:?}",
        saved.content_loss().losses()
    );
}
#[test]
fn normal_rows_do_not_add_a_row_grid_sidecar() {
    let c = load_native_topology("rowspan");
    let b = c.export_hwpx_native().unwrap();
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(&b)).unwrap();
    assert!(z.by_name(ROW_GRID).is_err());
    assert_xml_rows(&b, 2);
}
/// 첫 문단 표마다 칸에 든 그림·도형의 (표, 칸, 자리와 크기, [테두리 소유, 셀에 붙은 그리기]).
fn cell_drawings(c: &DocumentCore) -> Vec<(usize, usize, [u32; 4], [bool; 2])> {
    let mut out = Vec::new();
    let tables = (c.document().sections[0].paragraphs[0].controls.iter()).filter_map(|c| match c {
        Control::Table(t) => Some(t),
        _ => None,
    });
    for (ti, t) in tables.enumerate() {
        for (ci, cell) in t.cells.iter().enumerate() {
            for ctrl in cell.paragraphs.iter().flat_map(|p| &p.controls) {
                let a = match ctrl {
                    Control::Picture(p) => &p.common,
                    Control::Shape(s) => s.common(),
                    _ => continue,
                };
                let rect = [a.horizontal_offset, a.vertical_offset, a.width, a.height];
                let marks = [a.cell_border_paint.is_some(), a.cell_frame_paint];
                out.push((ti, ci, rect, marks));
            }
        }
    }
    out
}
#[test]
fn row_projection_rejects_ambiguous_ids_and_physical_holes() {
    let mut c = merged_native();
    let original = root(&c).1.clone();
    c.document_mut().sections[0].paragraphs[0]
        .controls
        .push(Control::Table(Box::new(original)));
    // 번호가 같은 사본이 있어도 칸에 남은 그림을 그대로 저장한다. 테두리 소유는 생기지 않는다.
    let before = cell_drawings(&c);
    assert!(!before.is_empty());
    for bytes in [
        c.export_hwpx_native().unwrap(),
        c.export_hwp_with_adapter_snapshot().unwrap(),
    ] {
        let saved = DocumentCore::from_bytes(&bytes).unwrap();
        assert_eq!(cell_drawings(&saved), before);
    }
    let mut c = merged_native();
    let ci = root(&c).0;
    let Control::Table(t) = &mut c.document_mut().sections[0].paragraphs[0].controls[ci] else {
        panic!()
    };
    for cell in &mut t.cells {
        cell.row_span = 1;
    }
    assert!(c
        .export_hwpx_native()
        .unwrap_err()
        .to_string()
        .contains("빈 논리 행"));
    let mut c = merged_native();
    let ci = root(&c).0;
    let Control::Table(t) = &mut c.document_mut().sections[0].paragraphs[0].controls[ci] else {
        panic!()
    };
    t.cells.push(t.cells[0].clone());
    assert!(c
        .export_hwpx_native()
        .unwrap_err()
        .to_string()
        .contains("빈 논리 행"));
    let mut c = merged_native();
    let ci = root(&c).0;
    let Control::Table(t) = &mut c.document_mut().sections[0].paragraphs[0].controls[ci] else {
        panic!()
    };
    t.zones.push(rhwp::model::table::TableZone {
        start_row: 1,
        end_row: 1,
        start_col: 0,
        end_col: 1,
        border_fill_id: t.border_fill_id,
    });
    // 셀 없는 행만 덮는 범위도 잃지 않고 저장한다. 표준 행에는 모두 셀이 있다.
    let zones = |c: &DocumentCore| {
        (root(c).1.zones.iter())
            .map(|z| (z.start_row, z.start_col, z.end_row, z.end_col))
            .collect::<Vec<_>>()
    };
    let before = (table_topology(&c), zones(&c));
    let bytes = c.export_hwpx_native().unwrap();
    assert_xml_rows(&bytes, 1);
    let restored = DocumentCore::from_bytes(&bytes).unwrap();
    assert_eq!((table_topology(&restored), zones(&restored)), before);
}

fn topology_scope_load() -> (DocumentCore, usize) {
    let c = DocumentCore::from_pdf_bytes(
        &std::fs::read(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("pdf/issue7998/retained-border-structure/retained-pen.pdf"),
        )
        .unwrap(),
        &PdfImportOptions::default(),
    )
    .unwrap();
    let ci = c.document().sections[0].paragraphs[0]
        .controls
        .iter()
        .position(|v| matches!(v, Control::Table(_)))
        .unwrap();
    (c, ci)
}
fn topology_table(c: &mut DocumentCore, ci: usize) -> &mut Table {
    let Control::Table(t) = &mut c.document_mut().sections[0].paragraphs[0].controls[ci] else {
        panic!()
    };
    t
}
fn clear_topology_paint(ctrl: &mut Control) {
    match ctrl {
        Control::Shape(s) => {
            s.common_mut().cell_border_paint = None;
            s.common_mut().cell_frame_paint = false;
            s.common_mut().outside_cell_border_paint = None;
        }
        Control::Picture(p) => {
            p.common.cell_border_paint = None;
            p.common.cell_frame_paint = false;
            p.common.outside_cell_border_paint = None;
        }
        _ => {}
    }
}
fn clear_topology_cells(t: &mut Table) {
    for p in t.cells.iter_mut().flat_map(|c| &mut c.paragraphs) {
        for ctrl in &mut p.controls {
            clear_topology_paint(ctrl);
        }
    }
}
// In-memory ownership counterexamples, not independent Print/fidelity fixtures.
#[test]
fn outside_binding_alone_blocks_target() {
    let (mut c, ci) = topology_scope_load();
    clear_topology_cells(topology_table(&mut c, ci));
    let before = serde_json::to_vec(&c.document().sections[0].paragraphs).unwrap();
    assert!(c.merge_table_cells_native(0, 0, ci, 0, 0, 0, 1).is_err());
    assert_eq!(
        before,
        serde_json::to_vec(&c.document().sections[0].paragraphs).unwrap()
    );
}
#[test]
fn another_tables_owned_paint_does_not_block_target() {
    let (mut c, ci) = topology_scope_load();
    let original =
        serde_json::to_value(&c.document().sections[0].paragraphs[0].controls[ci]).unwrap();
    let mut candidate = topology_table(&mut c, ci).clone();
    clear_topology_cells(&mut candidate);
    candidate.common.instance_id = 9999;
    let next = c.document().sections[0].paragraphs[0].controls.len();
    c.document_mut().sections[0].paragraphs[0]
        .controls
        .push(Control::Table(Box::new(candidate)));
    c.merge_table_cells_native(0, 0, next, 0, 0, 0, 1).unwrap();
    assert_eq!(
        serde_json::to_value(&c.document().sections[0].paragraphs[0].controls[ci]).unwrap(),
        original
    );
}
#[test]
fn ordinary_drawings_are_not_border_authority() {
    let (mut c, ci) = topology_scope_load();
    for ctrl in &mut c.document_mut().sections[0].paragraphs[0].controls {
        clear_topology_paint(ctrl);
    }
    clear_topology_cells(topology_table(&mut c, ci));
    c.merge_table_cells_native(0, 0, ci, 0, 0, 0, 1).unwrap();
}
#[test]
fn child_owned_paint_does_not_block_parent() {
    let (mut c, ci) = topology_scope_load();
    let nested = topology_table(&mut c, ci).clone();
    for ctrl in &mut c.document_mut().sections[0].paragraphs[0].controls {
        clear_topology_paint(ctrl);
    }
    let t = topology_table(&mut c, ci);
    clear_topology_cells(t);
    t.common.instance_id = 9999;
    let place = t.cells[0]
        .paragraphs
        .iter_mut()
        .flat_map(|p| &mut p.controls)
        .find(|v| matches!(v, Control::Table(_)))
        .unwrap();
    *place = Control::Table(Box::new(nested));
    c.merge_table_cells_native(0, 0, ci, 0, 0, 0, 1).unwrap();
    let t = topology_table(&mut c, ci);
    assert!(t.cells.iter().flat_map(|c|&c.paragraphs).flat_map(|p|&p.controls).any(|v|matches!(v,Control::Table(t)if t.cells.iter().flat_map(|c|&c.paragraphs).flat_map(|p|&p.controls).any(|v|matches!(v,Control::Shape(s)if s.common().cell_border_paint.is_some())||matches!(v,Control::Picture(p)if p.common.cell_border_paint.is_some())))));
}

// Stage28: generated, explicitly closed compound perimeters. These are not the
// unmodified Hancom Print (whose endpoint extensions remain outside the proof).
fn load_merged_retained(name: &str) -> DocumentCore {
    DocumentCore::from_pdf_bytes(
        &std::fs::read(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join(format!("pdf/issue7998/merged-neighbor/{name}.pdf")),
        )
        .unwrap(),
        &PdfImportOptions::default(),
    )
    .unwrap()
}
fn merged_structure_edit(
    c: &mut DocumentCore,
    mode: usize,
) -> Result<String, rhwp::error::HwpError> {
    let ci = root(c).0;
    match mode {
        0..=5 => apply(c, mode),
        6 => c.insert_table_row_native(0, 0, ci, 1, true),
        7 => c.insert_table_column_native(0, 0, ci, 1, true),
        8 => c.delete_table_row_native(0, 0, ci, 0),
        _ => c.delete_table_column_native(0, 0, ci, 0),
    }
}
fn assert_merged_owned_sides(c: &DocumentCore) {
    use rhwp::model::border_paint::CellSide;
    assert!(tagged(c) > 0, "source ink has actual editable ownership");
    for cell in &root(c).1.cells {
        let mask = cell
            .paragraphs
            .iter()
            .flat_map(|p| &p.controls)
            .filter_map(|ctrl| {
                let common = match ctrl {
                    Control::Shape(s) => s.common(),
                    Control::Picture(p) => &p.common,
                    _ => return None,
                };
                let t = common.cell_border_paint.as_ref()?;
                Some(if t.sides != 0 {
                    t.sides
                } else {
                    match t.side {
                        CellSide::Left => 1,
                        CellSide::Right => 2,
                        CellSide::Top => 4,
                        CellSide::Bottom => 8,
                    }
                })
            })
            .fold(0, |a, b| a | b);
        assert_eq!(
            mask, 15,
            "all four real sides keep ownership, including long merged sides"
        );
        let fill = &c.document().doc_info.border_fills[cell.border_fill_id as usize - 1];
        assert!(fill.borders[..4]
            .iter()
            .all(|b| b.line_type == BorderLineType::None));
    }
}
fn assert_merged_text_in_cells(c: &DocumentCore) {
    use rhwp::renderer::render_tree::{BoundingBox, RenderNode, RenderNodeType};
    fn find(n: &RenderNode, ci: usize) -> Option<&RenderNode> {
        if matches!(&n.node_type, RenderNodeType::Table(t) if t.control_index == Some(ci) && t.cell_context.is_none())
        {
            return Some(n);
        }
        n.children.iter().find_map(|n| find(n, ci))
    }
    fn runs(n: &RenderNode, ci: usize, cell: usize, out: &mut Vec<(String, BoundingBox)>) {
        if let RenderNodeType::TextRun(t) = &n.node_type {
            if n.visible
                && !n.editor_only
                && !t.text.is_empty()
                && t.cell_context.as_ref().is_some_and(|p| {
                    p.path.len() == 1
                        && p.path[0].control_index == ci
                        && p.path[0].cell_index == cell
                })
            {
                out.push((t.text.clone(), n.bbox));
            }
        }
        for n in &n.children {
            runs(n, ci, cell, out);
        }
    }
    let (ci, model) = root(c);
    let tree = c.build_page_render_tree(0).unwrap();
    let table = find(&tree.root, ci).unwrap();
    let frames: Vec<_> = table
        .children
        .iter()
        .filter_map(|n| {
            if let RenderNodeType::TableCell(t) = &n.node_type {
                Some((t.model_cell_index.unwrap() as usize, n.bbox))
            } else {
                None
            }
        })
        .collect();
    assert_eq!(frames.len(), model.cells.len());
    for (index, frame) in frames {
        let mut found = vec![];
        runs(&tree.root, ci, index, &mut found);
        assert_eq!(
            found.iter().map(|t| t.0.as_str()).collect::<String>(),
            text(&model.cells[index].paragraphs)
        );
        for (_, b) in found {
            assert!(b.x >= frame.x - 0.01 && b.x + b.width <= frame.x + frame.width + 0.01);
            assert!(
                b.x >= tree.root.bbox.x - 0.01
                    && b.x + b.width <= tree.root.bbox.x + tree.root.bbox.width + 0.01,
                "source text remains on the paper after column insertion"
            );
            assert!(
                b.y >= frame.y - 0.01 && b.y + b.height <= frame.y + frame.height + 0.01,
                "actual text must remain in its logical cell"
            );
        }
    }
}
#[test]
fn merged_compound_source_has_real_perimeter_owners_without_inventing_interior_edges() {
    for (name, span, label) in [
        ("colspan-retained", (1, 2), "MERGED HEADER"),
        ("rowspan-retained", (2, 1), "MERGED LEFT"),
        ("rowspan-top-retained", (2, 1), "MERGED LEFT"),
    ] {
        let c = load_merged_retained(name);
        let table = root(&c).1;
        assert_eq!(
            (table.row_count, table.col_count, table.cells.len()),
            (2, 2, 3)
        );
        let cell = table
            .cells
            .iter()
            .find(|c| text(&c.paragraphs).contains(label))
            .unwrap();
        assert_eq!((cell.row_span, cell.col_span), span);
        assert_merged_owned_sides(&c);
        assert_merged_text_in_cells(&c);
    }
}
#[test]
fn merged_retained_neighbors_inherit_real_sides_across_structure_edits_and_both_saves() {
    // Counts follow the source's three logical cells and the insertion/deletion
    // operation; a new cut inside a merged cell expands its span, not its text.
    for (name, modes) in [
        ("colspan-retained", &[0, 1, 2, 3, 5, 6, 7, 8, 9][..]),
        ("rowspan-retained", &[2, 3, 7, 9][..]),
        ("rowspan-top-retained", &[0, 6][..]),
    ] {
        for &mode in modes {
            let mut c = load_merged_retained(name);
            let original = text(&c.document().sections[0].paragraphs);
            merged_structure_edit(&mut c, mode).unwrap();
            let t = root(&c).1;
            let dims = match mode {
                0 | 1 | 6 => (3, 2),
                2 | 3 | 7 => (2, 3),
                8 => (1, 2),
                _ => (2, 1),
            };
            assert_eq!((t.row_count, t.col_count), dims);
            assert_eq!(
                t.cells.len(),
                if mode >= 5 && mode != 6 && mode != 7 {
                    2
                } else if name.starts_with("colspan") && matches!(mode, 0 | 1 | 3) {
                    // 합친 머리 줄 옆에 넣은 줄은 그 줄처럼 합친 셀 하나다.
                    4
                } else {
                    5
                }
            );
            let after = text(&c.document().sections[0].paragraphs);
            if mode <= 3 || mode == 6 || mode == 7 {
                assert_eq!(after, original)
            } else {
                let removed = match (name, mode) {
                    ("colspan-retained", 5) => "LOWER RIGHT",
                    ("colspan-retained", 8) => "MERGED HEADER",
                    ("colspan-retained", 9) => "LOWER LEFT",
                    _ => "MERGED LEFT",
                };
                assert!(!after.contains(removed));
                assert_eq!(after, original.replace(removed, ""));
            }
            assert_merged_owned_sides(&c);
            assert_merged_text_in_cells(&c);
            let topology: Vec<_> = t
                .cells
                .iter()
                .map(|c| (c.row, c.col, c.row_span, c.col_span))
                .collect();
            for bytes in [
                c.export_hwp_with_adapter_snapshot().unwrap(),
                c.export_hwpx_native().unwrap(),
            ] {
                let n = DocumentCore::from_bytes(&bytes).unwrap();
                assert_eq!(text(&n.document().sections[0].paragraphs), after);
                assert_eq!(
                    root(&n)
                        .1
                        .cells
                        .iter()
                        .map(|c| (c.row, c.col, c.row_span, c.col_span))
                        .collect::<Vec<_>>(),
                    topology
                );
                assert_merged_owned_sides(&n);
                assert_merged_text_in_cells(&n);
            }
        }
    }
}
/// 줄을 넣어 합친 칸의 글이 줄보다 커지면 한컴처럼 줄을 글 높이까지 늘리고 띠를 그 격자에 다시 그린다.
#[test]
fn merged_retained_rows_grow_to_fit_content_instead_of_rejecting() {
    for mode in [0, 6] {
        let mut c = load_merged_retained("rowspan-retained");
        let original = text(&c.document().sections[0].paragraphs);
        merged_structure_edit(&mut c, mode).unwrap_or_else(|e| panic!("mode {mode}: {e}"));
        assert!(tagged(&c) > 0);
        assert_eq!(text(&c.document().sections[0].paragraphs), original);
        for bytes in [
            c.export_hwp_with_adapter_snapshot().unwrap(),
            c.export_hwpx_native().unwrap(),
        ] {
            let n = DocumentCore::from_bytes(&bytes).unwrap();
            assert_eq!(tagged(&n), tagged(&c), "mode {mode}");
            assert_eq!(text(&n.document().sections[0].paragraphs), original);
        }
    }
}

#[test]
fn merged_retained_unproven_grid_and_varying_side_reject_before_document_changes() {
    for (name, modes) in [
        ("rowspan-retained", &[1][..]),
        ("colspan-varying-side", &[0, 1, 2, 3, 4, 5][..]),
    ] {
        for &mode in modes {
            let mut c = load_merged_retained(name);
            assert!(tagged(&c) > 0);
            let before = (
                serde_json::to_value(&c.document().sections[0].paragraphs).unwrap(),
                c.serialize_event_log(),
                c.export_hwp_with_adapter_snapshot().unwrap(),
                c.export_hwpx_native().unwrap(),
                c.render_page_svg_native(0).unwrap(),
            );
            assert!(
                merged_structure_edit(&mut c, mode).is_err(),
                "{name} mode {mode}"
            );
            assert_eq!(
                before,
                (
                    serde_json::to_value(&c.document().sections[0].paragraphs).unwrap(),
                    c.serialize_event_log(),
                    c.export_hwp_with_adapter_snapshot().unwrap(),
                    c.export_hwpx_native().unwrap(),
                    c.render_page_svg_native(0).unwrap()
                )
            );
        }
    }
}

/// 세로 병합 셀 옆 칸을 지우면 한컴처럼 줄 격자선은 남고(2×1) 병합 셀 하나만 남는다. 그 셀은 네
/// 변의 원본 그림을 그대로 소유하고, 지운 칸의 글만 빠진다. 되돌리기와 HWP·HWPX 다시 열기도 같다.
#[test]
fn rowspan_retained_column_delete_keeps_the_merged_cell_owned() {
    let mut c = load_merged_retained("rowspan-retained");
    let original = text(&c.document().sections[0].paragraphs);
    let removed: Vec<String> = root(&c)
        .1
        .cells
        .iter()
        .filter(|x| x.col == 1)
        .map(|x| text(&x.paragraphs))
        .collect();
    assert_eq!(removed.len(), 2);
    let want_text = removed
        .iter()
        .fold(original.clone(), |t, r| t.replacen(r.as_str(), "", 1));
    let tagged_before = tagged(&c);
    let source = c.export_hwpx_native().unwrap();
    let snapshot = c.save_snapshot_native();
    merged_structure_edit(&mut c, 5).unwrap();
    let spans = |t: &Table| {
        t.cells
            .iter()
            .map(|x| (x.row, x.col, x.row_span, x.col_span))
            .collect::<Vec<_>>()
    };
    let t = root(&c).1;
    assert_eq!((t.row_count, t.col_count), (2, 1));
    assert_eq!(spans(t), vec![(0, 0, 2, 1)]);
    assert_eq!(text(&c.document().sections[0].paragraphs), want_text);
    assert_merged_owned_sides(&c);
    assert_merged_text_in_cells(&c);
    for n in reopened(&c) {
        let t = root(&n).1;
        assert_eq!((t.row_count, t.col_count), (2, 1), "reopened");
        assert_eq!(spans(t), vec![(0, 0, 2, 1)], "reopened");
        assert_eq!(text(&n.document().sections[0].paragraphs), want_text);
        assert_eq!(tagged(&n), tagged(&c), "reopened");
        assert_merged_owned_sides(&n);
        assert_merged_text_in_cells(&n);
    }
    c.restore_snapshot_native(snapshot).unwrap();
    assert_eq!(c.export_hwpx_native().unwrap(), source, "undo");
    assert_eq!(tagged(&c), tagged_before, "undo");
    assert_eq!(text(&c.document().sections[0].paragraphs), original, "undo");
}

/// 합친 머리 줄 아래 줄을 지우면 합친 칸 하나만 남는다. 열 지우기(rowspan)와 대칭으로 테두리 소유를 지킨다.
#[test]
fn colspan_retained_row_delete_keeps_the_merged_cell_owned() {
    let mut c = load_merged_retained("colspan-retained");
    let original = text(&c.document().sections[0].paragraphs);
    let removed: Vec<String> = root(&c)
        .1
        .cells
        .iter()
        .filter(|x| x.row == 1)
        .map(|x| text(&x.paragraphs))
        .collect();
    assert_eq!(removed.len(), 2);
    let want_text = removed
        .iter()
        .fold(original.clone(), |t, r| t.replacen(r.as_str(), "", 1));
    let tagged_before = tagged(&c);
    let source = c.export_hwpx_native().unwrap();
    let snapshot = c.save_snapshot_native();
    merged_structure_edit(&mut c, 4).unwrap();
    let spans = |t: &Table| {
        t.cells
            .iter()
            .map(|x| (x.row, x.col, x.row_span, x.col_span))
            .collect::<Vec<_>>()
    };
    let t = root(&c).1;
    assert_eq!((t.row_count, t.col_count), (1, 2));
    assert_eq!(spans(t), vec![(0, 0, 1, 2)]);
    assert_eq!(text(&c.document().sections[0].paragraphs), want_text);
    assert_merged_owned_sides(&c);
    assert_merged_text_in_cells(&c);
    for n in reopened(&c) {
        let t = root(&n).1;
        assert_eq!((t.row_count, t.col_count), (1, 2), "reopened");
        assert_eq!(spans(t), vec![(0, 0, 1, 2)], "reopened");
        assert_eq!(text(&n.document().sections[0].paragraphs), want_text);
        assert_eq!(tagged(&n), tagged(&c), "reopened");
        assert_merged_owned_sides(&n);
        assert_merged_text_in_cells(&n);
    }
    c.restore_snapshot_native(snapshot).unwrap();
    assert_eq!(c.export_hwpx_native().unwrap(), source, "undo");
    assert_eq!(tagged(&c), tagged_before, "undo");
    assert_eq!(text(&c.document().sections[0].paragraphs), original, "undo");
}

/// 세로로 합친 칸이 걸친 아래 줄을 지우면 합친 칸은 한 줄이 된다(devel #9095처럼 높이도 준다). 테두리 소유를 지킨다.
#[test]
fn rowspan_retained_row_delete_keeps_the_merged_cell_owned() {
    let mut c = load_merged_retained("rowspan-retained");
    let original = text(&c.document().sections[0].paragraphs);
    let removed: Vec<String> = root(&c)
        .1
        .cells
        .iter()
        .filter(|x| x.row == 1)
        .map(|x| text(&x.paragraphs))
        .collect();
    assert_eq!(removed.len(), 1);
    let want_text = removed
        .iter()
        .fold(original.clone(), |t, r| t.replacen(r.as_str(), "", 1));
    let tagged_before = tagged(&c);
    let source = c.export_hwpx_native().unwrap();
    let snapshot = c.save_snapshot_native();
    merged_structure_edit(&mut c, 4).unwrap();
    let spans = |t: &Table| {
        t.cells
            .iter()
            .map(|x| (x.row, x.col, x.row_span, x.col_span))
            .collect::<Vec<_>>()
    };
    let t = root(&c).1;
    assert_eq!((t.row_count, t.col_count), (1, 2));
    assert_eq!(spans(t), vec![(0, 0, 1, 1), (0, 1, 1, 1)]);
    assert_eq!(text(&c.document().sections[0].paragraphs), want_text);
    assert_merged_owned_sides(&c);
    assert_merged_text_in_cells(&c);
    for n in reopened(&c) {
        let t = root(&n).1;
        assert_eq!((t.row_count, t.col_count), (1, 2), "reopened");
        assert_eq!(spans(t), vec![(0, 0, 1, 1), (0, 1, 1, 1)], "reopened");
        assert_eq!(text(&n.document().sections[0].paragraphs), want_text);
        assert_eq!(tagged(&n), tagged(&c), "reopened");
        assert_merged_owned_sides(&n);
        assert_merged_text_in_cells(&n);
    }
    c.restore_snapshot_native(snapshot).unwrap();
    assert_eq!(c.export_hwpx_native().unwrap(), source, "undo");
    assert_eq!(tagged(&c), tagged_before, "undo");
    assert_eq!(text(&c.document().sections[0].paragraphs), original, "undo");
}

/// 세로로 합친 칸이 시작하는 위 줄을 지워도 합친 칸은 한 줄로 남고 테두리 소유를 지킨다.
#[test]
fn rowspan_retained_top_row_delete_keeps_the_merged_cell_owned() {
    let mut c = load_merged_retained("rowspan-retained");
    let original = text(&c.document().sections[0].paragraphs);
    let removed: Vec<String> = root(&c)
        .1
        .cells
        .iter()
        .filter(|x| x.row == 0 && x.row_span == 1)
        .map(|x| text(&x.paragraphs))
        .collect();
    assert_eq!(removed.len(), 1);
    let want_text = removed
        .iter()
        .fold(original.clone(), |t, r| t.replacen(r.as_str(), "", 1));
    let tagged_before = tagged(&c);
    let source = c.export_hwpx_native().unwrap();
    let snapshot = c.save_snapshot_native();
    merged_structure_edit(&mut c, 8).unwrap();
    let spans = |t: &Table| {
        t.cells
            .iter()
            .map(|x| (x.row, x.col, x.row_span, x.col_span))
            .collect::<Vec<_>>()
    };
    let t = root(&c).1;
    assert_eq!((t.row_count, t.col_count), (1, 2));
    assert_eq!(spans(t), vec![(0, 0, 1, 1), (0, 1, 1, 1)]);
    assert_eq!(text(&c.document().sections[0].paragraphs), want_text);
    assert_merged_owned_sides(&c);
    assert_merged_text_in_cells(&c);
    for n in reopened(&c) {
        let t = root(&n).1;
        assert_eq!((t.row_count, t.col_count), (1, 2), "reopened");
        assert_eq!(spans(t), vec![(0, 0, 1, 1), (0, 1, 1, 1)], "reopened");
        assert_eq!(text(&n.document().sections[0].paragraphs), want_text);
        assert_eq!(tagged(&n), tagged(&c), "reopened");
        assert_merged_owned_sides(&n);
        assert_merged_text_in_cells(&n);
    }
    c.restore_snapshot_native(snapshot).unwrap();
    assert_eq!(c.export_hwpx_native().unwrap(), source, "undo");
    assert_eq!(tagged(&c), tagged_before, "undo");
    assert_eq!(text(&c.document().sections[0].paragraphs), original, "undo");
}

fn load_nested(key: &str) -> (DocumentCore, [(usize, usize, usize); 2]) {
    let c = DocumentCore::from_pdf_bytes(
        &std::fs::read(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join(format!("pdf/issue7998/{key}.pdf")),
        )
        .unwrap(),
        &PdfImportOptions::default(),
    )
    .unwrap();
    let ci = root(&c).0;
    let (cell, para, inner) = root(&c)
        .1
        .cells
        .iter()
        .enumerate()
        .find_map(|(i, cell)| {
            cell.paragraphs.iter().enumerate().find_map(|(p, para)| {
                para.controls
                    .iter()
                    .position(|c| matches!(c, Control::Table(_)))
                    .map(|n| (i, p, n))
            })
        })
        .unwrap();
    (c, [(ci, cell, para), (inner, 0, 0)])
}
/// 바깥 표 칸 안의 첫 표(다시 연 문서에서도 같은 표를 찾는다).
fn nested(c: &DocumentCore, _path: &[(usize, usize, usize); 2]) -> Table {
    root(c)
        .1
        .cells
        .iter()
        .flat_map(|cell| &cell.paragraphs)
        .flat_map(|p| &p.controls)
        .find_map(|ctrl| match ctrl {
            Control::Table(t) => Some((**t).clone()),
            _ => None,
        })
        .unwrap()
}
/// 칸 테두리 그림 조각: (표 기준 x, y, 너비, 높이, 그림 잘라내기 또는 사각형, 변).
type Piece = (i64, i64, u32, u32, [i32; 4], u8);
fn pieces(t: &Table) -> std::collections::BTreeSet<Piece> {
    let x: Vec<i64> = std::iter::once(0)
        .chain(t.get_column_widths().iter().scan(0i64, |a, w| {
            *a += i64::from(*w);
            Some(*a)
        }))
        .collect();
    let y: Vec<i64> = std::iter::once(0)
        .chain(t.get_row_heights().iter().scan(0i64, |a, h| {
            *a += i64::from(*h);
            Some(*a)
        }))
        .collect();
    let mut out = std::collections::BTreeSet::new();
    for cell in &t.cells {
        for ctrl in cell.paragraphs.iter().flat_map(|p| &p.controls) {
            let (a, crop) = match ctrl {
                Control::Picture(p) => (
                    &p.common,
                    [p.crop.left, p.crop.top, p.crop.right, p.crop.bottom],
                ),
                Control::Shape(s) => (s.common(), [0; 4]),
                _ => continue,
            };
            let Some(tag) = a.cell_border_paint else {
                continue;
            };
            assert_eq!(tag.sides, 0, "one side per source piece");
            out.insert((
                x[cell.col as usize]
                    + i64::from(cell.padding.left)
                    + i64::from(a.horizontal_offset as i32),
                y[cell.row as usize]
                    + i64::from(cell.padding.top)
                    + i64::from(a.vertical_offset as i32),
                a.width,
                a.height,
                crop,
                tag.side as u8,
            ));
        }
    }
    out
}
fn reopened(c: &DocumentCore) -> [DocumentCore; 2] {
    [
        DocumentCore::from_bytes(&c.export_hwp_with_adapter_snapshot().unwrap()).unwrap(),
        DocumentCore::from_bytes(&c.export_hwpx_native().unwrap()).unwrap(),
    ]
}

#[test]
fn nested_painted_cells_keep_their_edges_through_background_and_row_edits() {
    let (mut doc, path) = load_nested("nested-dash-image");
    let original = nested(&doc, &path);
    let before = pieces(&original);
    assert!(!before.is_empty());
    doc.set_cell_background_image_by_path_native(
        0,
        0,
        &path,
        0,
        include_bytes!("../fixtures/issue_9146/cell_bg_fill_a.png"),
        "png",
    )
    .unwrap();
    let filled = nested(&doc, &path);
    assert_ne!(
        filled.cells[0].border_fill_id,
        original.cells[0].border_fill_id
    );
    assert_eq!(pieces(&filled), before);
    doc.clear_cell_background_image_by_path_native(0, 0, &path, 0)
        .unwrap();
    doc.split_table_by_path_native(0, 0, &path, 1).unwrap();
    assert_eq!(nested(&doc, &path).row_count, 1);
    doc.merge_table_with_next_by_path_native(0, 0, &path)
        .unwrap();
    for opened in std::iter::once(&doc).chain(reopened(&doc).iter()) {
        let table = nested(opened, &path);
        assert_eq!(table.row_count, original.row_count);
        assert_eq!(pieces(&table), before);
    }
}

#[test]
fn nested_painted_edge_moves_with_the_selected_cell_and_survives_both_saves() {
    let (mut doc, path) = load_nested("nested-dash-image");
    let original = nested(&doc, &path);
    let before = pieces(&original);
    assert!(!before.is_empty());
    doc.move_table_cell_edge_by_path_native(
        0,
        0,
        &path,
        0,
        (0, 0),
        rhwp::model::table::CellSizeAxis::Width,
        100,
    )
    .unwrap();
    let moved = nested(&doc, &path);
    assert_eq!(moved.cells[0].width, original.cells[0].width + 100);
    assert_eq!(moved.cells[1].width, original.cells[1].width - 100);
    assert_eq!(moved.cells[2].width, original.cells[2].width);
    let after = pieces(&moved);
    assert_eq!(after.len(), before.len());
    assert_ne!(after, before);
    for opened in reopened(&doc) {
        assert_eq!(pieces(&nested(&opened, &path)), after);
    }
}

#[test]
fn nested_painted_cell_geometry_rejects_only_edits_that_break_ownership() {
    let (mut doc, path) = load_nested("nested-dash-image");
    let table = nested(&doc, &path);
    let cell = &table.cells[0];
    let snapshot = |doc: &DocumentCore| {
        (
            serde_json::to_value(&doc.document().sections[0].paragraphs).unwrap(),
            doc.serialize_event_log(),
            doc.export_hwp_with_adapter_snapshot().unwrap(),
            doc.export_hwpx_native().unwrap(),
        )
    };
    let before = snapshot(&doc);
    for patch in [
        serde_json::json!({"width":cell.width+100}),
        serde_json::json!({"height":cell.height+100}),
        serde_json::json!({"paddingLeft":cell.padding.left+100}),
        serde_json::json!({"paddingTop":cell.padding.top+100,"verticalAlign":2,"fillType":"solid","fillColor":"#ff0000"}),
    ] {
        assert!(
            doc.set_cell_properties_by_path_native(0, 0, &path, 0, &patch.to_string())
                .is_err(),
            "{patch}"
        );
        assert_eq!(snapshot(&doc), before, "{patch}");
    }
    // 같은 폭과 소유 판정에 쓰이지 않는 여백은 허용한다. 다른 칸도 계속 편집할 수 있어야 한다.
    let allowed = serde_json::json!({"width":cell.width,"paddingRight":cell.padding.right+100,"paddingBottom":cell.padding.bottom+100});
    doc.set_cell_properties_by_path_native(0, 0, &path, 0, &allowed.to_string())
        .unwrap();
    doc.set_cell_properties_by_path_native(0, 0, &path, 1, r#"{"verticalAlign":2}"#)
        .unwrap();
    let expected = pieces(&table);
    assert!(!expected.is_empty());
    for saved in std::iter::once(&doc).chain(reopened(&doc).iter()) {
        let after = nested(saved, &path);
        assert_eq!(after.cells[0].padding.right, cell.padding.right + 100);
        assert_eq!(after.cells[0].padding.bottom, cell.padding.bottom + 100);
        assert_eq!(
            after.cells[1].vertical_align,
            rhwp::model::table::VerticalAlign::Bottom
        );
        assert_eq!(pieces(&after), expected);
    }
}

/// 칸 안 표의 PDF 칸 테두리가 점선 그림·무늬 조각이라 실선과 같다고 증명할 수 없어도 한컴처럼
/// 셀을 합친다. 합친 셀 안으로 사라진 변의 그림만 지우고, 나머지 변의 원본 그림은 같은 자리·같은
/// 잘라내기 그대로 합친 셀로 옮긴다. 되돌리기와 HWP·HWPX 다시 열기도 그 상태를 지킨다.
#[test]
fn nested_dashed_paint_merges_keeping_every_untouched_edge_exact() {
    for key in ["nested-dash-image", "nested-periodic-image"] {
        let (mut c, path) = load_nested(key);
        let table = nested(&c, &path);
        assert_layout_on_grid(&c, &table, true, key);
        let before = pieces(&table);
        assert!(!before.is_empty(), "{key}: source paint is tagged");
        // 합치면 사라지는 변: 첫 줄 두 칸 사이의 세로선(x=첫 칸 너비).
        let mid = i64::from(table.get_column_widths()[0]);
        let height = i64::from(table.get_row_heights()[0]);
        let gone = |p: &Piece| p.5 < 2 && (p.0 - mid).abs() <= 250 && p.1 < height;
        let kept: std::collections::BTreeSet<_> =
            before.iter().filter(|p| !gone(p)).copied().collect();
        assert!(kept.len() < before.len(), "{key}: the inner line had paint");
        let fills_before: Vec<_> = table
            .cells
            .iter()
            .map(|cell| {
                c.document().doc_info.border_fills[cell.border_fill_id as usize - 1].clone()
            })
            .collect();
        let original = c.export_hwpx_native().unwrap();
        let snapshot = c.save_snapshot_native();
        c.merge_table_cells_by_path(0, 0, &path, 0, 0, 0, 1)
            .unwrap_or_else(|e| panic!("{key}: {e}"));
        let merged = nested(&c, &path);
        assert_eq!(merged.cells.len(), 3, "{key}");
        // 합친 칸의 글이 줄보다 크면 줄이 늘고 그 아래 그림은 함께 내려간다. 늘지 않으면 그대로다.
        assert_refit(
            &before,
            gone,
            &lines(&table),
            &lines(&merged),
            &pieces(&merged),
            key,
        );
        let kept = pieces(&merged);
        // 새 경계가 없으므로 기본 테두리는 그대로다.
        assert_eq!(
            c.document().doc_info.border_fills[merged.cells[0].border_fill_id as usize - 1],
            fills_before[0],
            "{key}"
        );
        let edited = c.export_hwpx_native().unwrap();
        for n in reopened(&c) {
            let t = nested(&n, &path);
            assert_eq!(t.cells.len(), 3, "{key}");
            assert_eq!(pieces(&t), kept, "{key}: reopened paint");
        }
        c.restore_snapshot_native(snapshot).unwrap();
        assert_eq!(c.export_hwpx_native().unwrap(), original, "{key}: undo");
        assert_eq!(pieces(&nested(&c, &path)), before, "{key}: undo");
        for n in reopened(&c) {
            let t = nested(&n, &path);
            assert_eq!(t.cells.len(), 4, "{key}");
            assert_eq!(pieces(&t), before, "{key}: undo reopened");
            assert_layout_on_grid(&n, &t, true, key);
        }
        // 다시 합쳐도 같은 결과다.
        c.merge_table_cells_by_path(0, 0, &path, 0, 0, 0, 1)
            .unwrap();
        assert_eq!(c.export_hwpx_native().unwrap(), edited, "{key}: redo");
    }
}

/// 셀을 나누면 새로 생긴 경계만 원본 점선에 가장 가까운 한컴 선(0.5pt 선의 2pt 켜짐·2pt 꺼짐은 파선)
/// 으로 그리고, 원래 바깥 변의 그림은 새 셀 경계에서 잘라 나눠 같은 자리에 그대로 둔다.
#[test]
fn nested_dashed_paint_split_draws_only_the_new_line_natively() {
    let (mut c, path) = load_nested("nested-dash-image");
    let table = nested(&c, &path);
    let before = pieces(&table);
    let width = i64::from(table.get_column_widths()[0]);
    let height = i64::from(table.get_row_heights()[0]);
    c.split_table_cells_by_path(0, 0, &path, (0, 0, 0, 0), 1, 2, false, false)
        .unwrap();
    for t in std::iter::once(nested(&c, &path)).chain(reopened(&c).iter().map(|n| nested(n, &path)))
    {
        let after = pieces(&t);
        // 나뉜 첫 칸의 위·아래 변 그림은 두 조각이 되고, 나머지 그림은 그대로다.
        let untouched = |p: &&Piece| !(p.5 >= 2 && p.0 < width && p.1 < height);
        assert_eq!(
            after.iter().filter(untouched).collect::<Vec<_>>(),
            before.iter().filter(untouched).collect::<Vec<_>>()
        );
        for side in [2u8, 3] {
            let old: Vec<_> = before
                .iter()
                .filter(|p| p.5 == side && p.0 < width && p.1 < height)
                .collect();
            let new: Vec<_> = after
                .iter()
                .filter(|p| p.5 == side && p.0 < width && p.1 < height)
                .collect();
            assert_eq!((old.len(), new.len()), (1, 2));
            // 두 조각은 원래 조각의 자리와 잘라내기 구간을 빈틈없이 나눈다.
            assert_eq!(new[0].0, old[0].0);
            assert_eq!(new[0].0 + i64::from(new[0].2), new[1].0);
            assert_eq!(
                new[1].0 + i64::from(new[1].2),
                old[0].0 + i64::from(old[0].2)
            );
            assert_eq!((new[0].4[0], new[1].4[2]), (old[0].4[0], old[0].4[2]));
            assert_eq!(new[0].4[2], new[1].4[0]);
        }
    }
    // 새 세로선 양쪽 셀에만 파선 기본 테두리가 생긴다.
    for (n, doc) in std::iter::once(&c).chain(reopened(&c).iter()).enumerate() {
        let t = nested(doc, &path);
        let fill = |r: u16, col: u16| {
            let cell = t.cells.iter().find(|x| x.row == r && x.col == col).unwrap();
            doc.document().doc_info.border_fills[cell.border_fill_id as usize - 1].clone()
        };
        let (left, right) = (fill(0, 0), fill(0, 1));
        assert_eq!(left.borders[1].line_type, BorderLineType::Dash, "copy {n}");
        assert_eq!(right.borders[0].line_type, BorderLineType::Dash, "copy {n}");
        assert_eq!(left.borders[1].color, 0, "copy {n}");
        for (f, side) in [
            (&left, 0),
            (&left, 2),
            (&left, 3),
            (&right, 1),
            (&right, 2),
            (&right, 3),
        ] {
            assert_eq!(f.borders[side].line_type, BorderLineType::None, "copy {n}");
        }
    }
}

/// 표의 줄 경계선 자리(HWPUNIT, 표 위 기준).
fn lines(t: &Table) -> Vec<i64> {
    std::iter::once(0)
        .chain(t.get_row_heights().iter().scan(0i64, |a, h| {
            *a += i64::from(*h);
            Some(*a)
        }))
        .collect()
}

/// 줄 높이를 늘린 편집 뒤 셀 안 칸 테두리 그림(`pieces`)이 있어야 할 자리. `gone`은 편집으로 사라진
/// 변의 조각이다. 가로 변 그림은 제 줄 경계선과 함께 옮긴다. 높이가 그대로인 줄의 세로 변 그림도
/// 그 줄과 함께 그대로 옮긴다. 늘어난 줄의 세로 변은 원본과 같은 그림(너비, 가로 잘라내기)의 조각이
/// 그 변을 빈틈없이 덮는다. 그 밖의 그림은 없다.
fn assert_refit(
    before: &std::collections::BTreeSet<Piece>,
    gone: impl Fn(&Piece) -> bool,
    y0: &[i64],
    y1: &[i64],
    after: &std::collections::BTreeSet<Piece>,
    label: &str,
) {
    assert_eq!(y0.len(), y1.len(), "{label}: rows are kept");
    let line = |y: i64| y0.iter().position(|&v| (v - y).abs() <= 1);
    let row = |p: &Piece| {
        (0..y0.len() - 1).find(|&r| p.1 >= y0[r] - 1 && p.1 + i64::from(p.3) <= y0[r + 1] + 1)
    };
    let grown = |r: usize| y1[r + 1] - y1[r] != y0[r + 1] - y0[r];
    assert!(
        (0..y0.len() - 1).all(|r| y1[r + 1] - y1[r] >= y0[r + 1] - y0[r]),
        "{label}: rows never shrink"
    );
    let mut exact = std::collections::BTreeSet::new();
    let mut groups: std::collections::BTreeMap<(i64, u8, usize), Vec<Piece>> =
        std::collections::BTreeMap::new();
    for p in before.iter().filter(|p| !gone(p)) {
        if p.5 >= 2 {
            let at = if p.5 == 2 { p.1 } else { p.1 + i64::from(p.3) };
            let b = line(at).unwrap_or_else(|| panic!("{label}: {p:?} is off the grid"));
            exact.insert((p.0, p.1 + y1[b] - y0[b], p.2, p.3, p.4, p.5));
            continue;
        }
        let r = row(p).unwrap_or_else(|| panic!("{label}: {p:?} spans rows"));
        if grown(r) {
            groups.entry((p.0, p.5, r)).or_default().push(*p);
        } else {
            exact.insert((p.0, p.1 + y1[r] - y0[r], p.2, p.3, p.4, p.5));
        }
    }
    let mut rest: Vec<Piece> = after
        .iter()
        .filter(|p| !exact.contains(*p))
        .copied()
        .collect();
    assert_eq!(
        after.len() - rest.len(),
        exact.len(),
        "{label}: unchanged and moved pieces stay exact"
    );
    for ((x, side, r), group) in groups {
        let g0 = group.iter().map(|p| p.1).min().unwrap();
        let g1 = group.iter().map(|p| p.1 + i64::from(p.3)).max().unwrap();
        let (want0, want1) = (g0 + y1[r] - y0[r], g1 + y1[r + 1] - y0[r + 1]);
        let (mut mine, others): (Vec<Piece>, Vec<Piece>) = rest.into_iter().partition(|p| {
            p.0 == x && p.5 == side && p.1 >= y1[r] - 2 && p.1 + i64::from(p.3) <= y1[r + 1] + 2
        });
        rest = others;
        mine.sort_by_key(|p| p.1);
        assert!(
            !mine.is_empty(),
            "{label}: grown side ({x}, {side}) keeps paint"
        );
        assert!(mine[0].1 <= want0 + 2, "{label}: {:?} starts late", mine[0]);
        let mut end = want0;
        for p in &mine {
            assert!(p.1 <= end + 1, "{label}: gap before {p:?}");
            assert!(
                group
                    .iter()
                    .any(|g| g.2 == p.2 && g.4[0] == p.4[0] && g.4[2] == p.4[2]),
                "{label}: {p:?} repeats the source stroke instead of stretching it"
            );
            end = end.max(p.1 + i64::from(p.3));
        }
        assert!(
            end >= want1 - 2,
            "{label}: grown side ({x}, {side}) ends at {end} < {want1}"
        );
    }
    assert!(rest.is_empty(), "{label}: stray paint {rest:?}");
}

/// 배치한 셀 상자 높이가 저장한 셀 높이와 같다: 칸 테두리 그림을 그린 격자가 실제 배치다.
/// `nested`면 바깥 표 칸 안의 표를 본다.
fn assert_layout_on_grid(c: &DocumentCore, model: &Table, nested: bool, label: &str) {
    use rhwp::renderer::render_tree::{RenderNode, RenderNodeType};
    use rhwp::renderer::{hwpunit_to_px, DEFAULT_DPI};
    fn find(n: &RenderNode, nested: bool) -> Option<&RenderNode> {
        if matches!(&n.node_type, RenderNodeType::Table(t) if t.cell_context.is_some() == nested) {
            return Some(n);
        }
        n.children.iter().find_map(|n| find(n, nested))
    }
    let tree = c.build_page_render_tree(0).unwrap();
    let table = find(&tree.root, nested).unwrap_or_else(|| panic!("{label}: table"));
    let mut seen = 0;
    for n in &table.children {
        let RenderNodeType::TableCell(t) = &n.node_type else {
            continue;
        };
        let cell = &model.cells[t.model_cell_index.unwrap() as usize];
        let want = hwpunit_to_px(cell.height as i32, DEFAULT_DPI);
        assert!(
            (n.bbox.height - want).abs() <= 0.05,
            "{label}: cell ({}, {}) is laid out {} px tall, stored {want} px",
            cell.row,
            cell.col,
            n.bbox.height
        );
        seen += 1;
    }
    assert_eq!(seen, model.cells.len(), "{label}");
}

/// 칸 안 표의 `(row, col)` 칸 끝에 `count`개 문단을 더한다.
fn add_nested_lines(
    c: &mut DocumentCore,
    path: &[(usize, usize, usize); 2],
    row: u16,
    col: u16,
    count: usize,
) {
    let cell = nested(c, path)
        .cells
        .iter()
        .position(|x| x.row == row && x.col == col)
        .unwrap();
    for k in 0..count {
        let len = nested(c, path).cells[cell].paragraphs[k]
            .text
            .chars()
            .count();
        let at = [path[0], (path[1].0, cell, k)];
        c.split_paragraph_in_cell_by_path(0, 0, &at, len, None)
            .unwrap();
        let at = [path[0], (path[1].0, cell, k + 1)];
        c.insert_text_in_cell_by_path(0, 0, &at, 0, &format!("LINE {k}"))
            .unwrap();
    }
}

/// 본문 표의 `(row, col)` 칸 끝에 `count`개 문단을 더한다.
fn add_root_lines(c: &mut DocumentCore, row: u16, col: u16, count: usize) {
    let (ci, t) = root(c);
    let cell = t
        .cells
        .iter()
        .position(|x| x.row == row && x.col == col)
        .unwrap();
    for k in 0..count {
        let len = root(c).1.cells[cell].paragraphs[k].text.chars().count();
        c.split_paragraph_in_cell_native(0, 0, ci, cell, k, len, None)
            .unwrap();
        c.insert_text_in_cell_native(0, 0, ci, cell, k + 1, 0, &format!("LINE {k}"))
            .unwrap();
    }
}

/// 점선 그림 표에서 줄보다 큰 글을 모은 칸 합치기는 한컴처럼 그 줄을 글 높이까지 늘린다. 셀 안 그림은
/// 늘어난 격자로 옮겨 아래 변·아래 줄의 그림이 새 자리로 내려가고, 늘어난 세로 변은 원본 점선을 이어
/// 붙여 덮는다. 합친 칸의 글은 새 폭으로 다시 짠 뒤 재므로(낡은 줄 정보가 아니다) 명령이 끝난 뒤의
/// 실제 배치도 그 격자다. 되돌리기와 HWP·HWPX 다시 열기도 같은 상태다.
#[test]
fn dashed_paint_merge_grows_the_row_and_moves_its_paint() {
    for key in ["nested-dash-image", "nested-periodic-image"] {
        let (mut c, path) = load_nested(key);
        // B 칸을 세 줄로 만든다. A와 합치면 네 줄 이상이라 30pt 줄을 넘는다.
        add_nested_lines(&mut c, &path, 0, 1, 2);
        let table = nested(&c, &path);
        let before = pieces(&table);
        let mid = i64::from(table.get_column_widths()[0]);
        let height = i64::from(table.get_row_heights()[0]);
        let gone = |p: &Piece| p.5 < 2 && (p.0 - mid).abs() <= 250 && p.1 < height;
        let original = c.export_hwpx_native().unwrap();
        let tagged_before = tagged(&c);
        let snapshot = c.save_snapshot_native();
        c.merge_table_cells_by_path(0, 0, &path, 0, 0, 0, 1)
            .unwrap_or_else(|e| panic!("{key}: {e}"));
        assert_eq!(
            c.check_position_marks_native(),
            Ok(()),
            "{key}: a paint cut in two is two objects"
        );
        let merged = nested(&c, &path);
        assert_eq!(
            (merged.row_count, merged.col_count, merged.cells.len()),
            (2, 2, 3)
        );
        assert!(
            merged.get_row_heights()[0] > table.get_row_heights()[0],
            "{key}: the merged row grows to its text"
        );
        assert_eq!(
            merged.get_row_heights()[1],
            table.get_row_heights()[1],
            "{key}"
        );
        let after = pieces(&merged);
        assert_refit(&before, gone, &lines(&table), &lines(&merged), &after, key);
        assert_layout_on_grid(&c, &merged, true, key);
        let edited = c.export_hwpx_native().unwrap();
        for (i, n) in reopened(&c).iter().enumerate() {
            let t = nested(n, &path);
            assert_eq!(lines(&t), lines(&merged), "{key} reopen {i}");
            assert_eq!(pieces(&t), after, "{key} reopen {i}");
            assert_eq!(tagged(n), tagged(&c), "{key} reopen {i}");
            assert_layout_on_grid(n, &t, true, key);
        }
        c.restore_snapshot_native(snapshot).unwrap();
        assert_eq!(c.export_hwpx_native().unwrap(), original, "{key}: undo");
        assert_eq!(pieces(&nested(&c, &path)), before, "{key}: undo");
        assert_eq!(tagged(&c), tagged_before, "{key}: undo");
        for n in reopened(&c) {
            assert_eq!(pieces(&nested(&n, &path)), before, "{key}: undo reopened");
        }
        c.merge_table_cells_by_path(0, 0, &path, 0, 0, 0, 1)
            .unwrap();
        assert_eq!(c.export_hwpx_native().unwrap(), edited, "{key}: redo");
    }
}

/// 본문 표의 점선 그림(쪽 기준 바깥 절반 포함)도 칸 합치기로 줄이 늘면 셀 안 그림을 늘어난 격자로 옮기고
/// 바깥 절반을 새 격자에 다시 묶는다. 되돌리기와 HWP·HWPX 다시 열기도 같은 상태다.
#[test]
fn root_dashed_paint_merge_grows_the_row_and_rebinds_outside_halves() {
    let mut c = DocumentCore::from_pdf_bytes(
        &std::fs::read(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("pdf/issue7998/nested-dash-parent.pdf"),
        )
        .unwrap(),
        &PdfImportOptions::default(),
    )
    .unwrap();
    // 첫 줄 오른쪽 칸에 문단 여섯 개를 더한다. 왼쪽 칸(글 두 줄과 칸 안 표)과 합치면 150pt 줄을 넘는다.
    add_root_lines(&mut c, 0, 1, 6);
    let table = root(&c).1.clone();
    let before = pieces(&table);
    assert!(!before.is_empty());
    let mid = i64::from(table.get_column_widths()[0]);
    let height = i64::from(table.get_row_heights()[0]);
    let gone = |p: &Piece| p.5 < 2 && (p.0 - mid).abs() <= 250 && p.1 < height;
    let tagged_before = tagged(&c);
    let original = c.export_hwpx_native().unwrap();
    let text_before = text(&c.document().sections[0].paragraphs);
    let snapshot = c.save_snapshot_native();
    let ci = root(&c).0;
    c.merge_table_cells_native(0, 0, ci, 0, 0, 0, 1).unwrap();
    let merged = root(&c).1.clone();
    assert_eq!(
        (merged.row_count, merged.col_count, merged.cells.len()),
        (2, 2, 3)
    );
    assert!(merged.get_row_heights()[0] > table.get_row_heights()[0]);
    let after = pieces(&merged);
    assert_refit(
        &before,
        gone,
        &lines(&table),
        &lines(&merged),
        &after,
        "root",
    );
    // 바깥 절반은 지운 안쪽 경계선의 것이 없어 그대로 묶인다(셀 안 절반 수만 줄었다).
    let gone_count = before.iter().filter(|p| gone(p)).count();
    assert!(
        tagged(&c) >= tagged_before - gone_count,
        "outside halves stay owned"
    );
    let sorted = |s: String| {
        let mut v: Vec<char> = s.chars().collect();
        v.sort_unstable();
        v
    };
    assert_eq!(
        sorted(text(&c.document().sections[0].paragraphs)),
        sorted(text_before)
    );
    for (i, n) in reopened(&c).iter().enumerate() {
        let t = root(n).1;
        assert_eq!(lines(t), lines(&merged), "reopen {i}");
        assert_eq!(pieces(t), after, "reopen {i}");
        assert_eq!(tagged(n), tagged(&c), "reopen {i}");
    }
    c.restore_snapshot_native(snapshot).unwrap();
    assert_eq!(c.export_hwpx_native().unwrap(), original, "undo");
    assert_eq!(pieces(root(&c).1), before, "undo");
    assert_eq!(tagged(&c), tagged_before, "undo");
}

/// 실선 띠 표에서도 칸 합치기는 합친 칸의 글을 새 폭으로 다시 짠 뒤 그 높이로 줄을 늘린다. 명령이 끝난
/// 뒤(호출자의 다시 짜기 뒤)의 실제 배치가 띠를 그린 격자와 같고, 되돌리기와 두 형식 저장도 그 상태다.
#[test]
fn banded_merge_fits_rows_to_reflowed_text() {
    let mut c = load();
    add_root_lines(&mut c, 0, 1, 10);
    let rows_before = root(&c).1.get_row_heights();
    let original = c.export_hwpx_native().unwrap();
    let snapshot = c.save_snapshot_native();
    let ci = root(&c).0;
    c.merge_table_cells_native(0, 0, ci, 0, 0, 0, 1).unwrap();
    let merged = root(&c).1.clone();
    assert!(
        merged.get_row_heights()[0] > rows_before[0],
        "the merged row grows"
    );
    assert_eq!(merged.get_row_heights()[1], rows_before[1]);
    topology_bands(&c, "merged");
    assert_layout_on_grid(&c, &merged, false, "merged");
    for n in reopened(&c) {
        assert_eq!(root(&n).1.get_row_heights(), merged.get_row_heights());
        topology_bands(&n, "reopened");
        assert_layout_on_grid(&n, root(&n).1, false, "reopened");
    }
    c.restore_snapshot_native(snapshot).unwrap();
    assert_eq!(c.export_hwpx_native().unwrap(), original, "undo");
    assert_eq!(root(&c).1.get_row_heights(), rows_before, "undo");
}

/// 줄을 하나씩 합치면 한컴처럼 격자선은 남아 줄·칸 수가 그대로고, 표 전체를 한 칸으로 합치면 한컴처럼
/// 격자가 한 칸이 된다. 실선 띠, 증명되지 않는 점선 그림, 기본 테두리 표가 같게 동작한다. 되돌리기와
/// HWP·HWPX 다시 열기도 같은 격자다.
#[test]
fn whole_row_and_table_merges_keep_the_grid_on_every_paint_path() {
    let loaders: [(&str, fn() -> DocumentCore); 3] = [
        ("band", load),
        ("unproven", || {
            DocumentCore::from_pdf_bytes(
                &std::fs::read(
                    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                        .join("pdf/issue7998/nested-dash-parent.pdf"),
                )
                .unwrap(),
                &PdfImportOptions::default(),
            )
            .unwrap()
        }),
        // 첫 줄이 이미 한 칸으로 합쳐진 기본 테두리 표.
        ("native", || load_native_topology("colspan")),
    ];
    for (label, load_path) in loaders {
        for whole_table in [false, true] {
            let mut c = load_path();
            let ci = root(&c).0;
            let (rows, cols) = (root(&c).1.row_count, root(&c).1.col_count);
            assert_eq!((rows, cols), (2, 2), "{label}");
            let painted = tagged(&c) > 0;
            let original = c.export_hwpx_native().unwrap();
            let snapshot = c.save_snapshot_native();
            if whole_table {
                c.merge_table_cells_native(0, 0, ci, 0, 0, 1, 1).unwrap();
            } else {
                // 두 줄을 차례로 합치면 가운데 세로 격자선을 쓰는 셀이 없다. 이미 한 칸인 줄은 그대로 둔다.
                for row in 0..2u16 {
                    if root(&c).1.cells.iter().filter(|x| x.row == row).count() > 1 {
                        c.merge_table_cells_native(0, 0, ci, row, 0, row, 1)
                            .unwrap_or_else(|e| panic!("{label}: {e}"));
                    }
                }
            }
            let spans = |t: &Table| {
                t.cells
                    .iter()
                    .map(|x| (x.row, x.col, x.row_span, x.col_span))
                    .collect::<Vec<_>>()
            };
            let (grid, want) = if whole_table {
                ((1, 1), vec![(0, 0, 1, 1)])
            } else {
                ((2, 2), vec![(0, 0, 1, 2), (1, 0, 1, 2)])
            };
            let t = root(&c).1;
            assert_eq!((t.row_count, t.col_count), grid, "{label} {whole_table}");
            assert_eq!(spans(t), want, "{label} {whole_table}");
            assert_eq!(tagged(&c) > 0, painted, "{label}: paint stays owned");
            for n in reopened(&c) {
                let t = root(&n).1;
                assert_eq!((t.row_count, t.col_count), grid, "{label} reopened");
                assert_eq!(spans(t), want, "{label} reopened");
                assert_eq!(tagged(&n), tagged(&c), "{label} reopened");
            }
            c.restore_snapshot_native(snapshot).unwrap();
            assert_eq!(c.export_hwpx_native().unwrap(), original, "{label}: undo");
        }
    }
}
