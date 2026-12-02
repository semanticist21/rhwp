use super::super::{invalid, validation::Resource};
use super::resources::Resources;
use crate::{
    error::HwpError,
    model::{
        control::Control,
        identity::walk::{walk, Node},
        paragraph::{CharShapeRef, Paragraph},
        shape::ShapeObject,
    },
};

pub(super) fn paragraphs(paras: &mut [Paragraph], resources: &Resources) -> Result<(), HwpError> {
    // Same owned tree as A's identity assignment, after strict support validation.
    // This pass changes only shared references; A assigns owned identities once afterward.
    walk(paras, |node| {
        match node {
            Node::Paragraph(p) => {
                let source_style = p.style_id;
                p.style_id = u8::try_from(resources.id(Resource::Style(p.style_id))?)
                    .map_err(|_| invalid("style exceeds u8"))?;
                p.para_shape_id = resources.id16(Resource::Para(p.para_shape_id))?;
                if p.char_shapes.is_empty() {
                    p.char_shapes.push(CharShapeRef {
                        start_pos: 0,
                        char_shape_id: resources.id(Resource::Char(0))?,
                    });
                } else {
                    for run in &mut p.char_shapes {
                        run.char_shape_id = resources.id(Resource::Char(run.char_shape_id))?;
                    }
                }
                if let Some((old, new)) = resources
                    .style_shapes
                    .get(&source_style)
                    .and_then(|s| s.para)
                {
                    if p.para_shape_id == old {
                        p.para_shape_id = new;
                    }
                }
                if !resources.style_shapes.is_empty() {
                    let mut cuts: Vec<_> = p.char_shapes.iter().map(|r| r.start_pos).collect();
                    for tag in p.range_tags.iter().filter(|r| r.tag >> 24 == 1) {
                        cuts.extend([tag.start, tag.end]);
                    }
                    cuts.sort_unstable();
                    cuts.dedup();
                    let mut shapes = Vec::new();
                    for pos in cuts {
                        let char_idx = p.utf16_pos_to_char_idx(pos);
                        let style = p
                            .char_style_id_at(char_idx)
                            .and_then(|id| u8::try_from(id).ok())
                            .unwrap_or(source_style);
                        let current = p
                            .char_shapes
                            .get(
                                p.char_shapes
                                    .partition_point(|r| r.start_pos <= pos)
                                    .saturating_sub(1),
                            )
                            .map_or(0, |r| r.char_shape_id);
                        let next = resources
                            .style_shapes
                            .get(&style)
                            .and_then(|s| s.chars)
                            .filter(|(old, _)| *old == current)
                            .map_or(current, |(_, new)| new);
                        if shapes
                            .last()
                            .is_none_or(|r: &CharShapeRef| r.char_shape_id != next)
                        {
                            shapes.push(CharShapeRef {
                                start_pos: pos,
                                char_shape_id: next,
                            });
                        }
                    }
                    p.char_shapes = shapes;
                }
                for tag in p.range_tags.iter_mut().filter(|r| r.tag >> 24 == 1) {
                    let old = u8::try_from(tag.tag & 0x00ff_ffff)
                        .map_err(|_| invalid("invalid character style"))?;
                    tag.tag = 0x0100_0000 | resources.id(Resource::Style(old))?;
                }
            }
            Node::Control(Control::Table(t)) => {
                t.border_fill_id = resources.border(t.border_fill_id)?;
                for zone in &mut t.zones {
                    zone.border_fill_id = resources.border(zone.border_fill_id)?;
                }
                for cell in &mut t.cells {
                    cell.border_fill_id = resources.border(cell.border_fill_id)?;
                }
            }
            Node::Control(Control::Picture(p)) | Node::Shape(ShapeObject::Picture(p)) => {
                p.image_attr.bin_data_id =
                    resources.id16(Resource::Image(p.image_attr.bin_data_id))?;
            }
            Node::Control(Control::Field(f)) => {
                if let Some(residue) = &mut f.guide_residue {
                    residue.char_shape_id = resources.id(Resource::Char(residue.char_shape_id))?;
                }
            }
            Node::Control(Control::CharOverlap(overlap)) => {
                for id in overlap
                    .char_shape_ids
                    .iter_mut()
                    .filter(|id| **id != u32::MAX)
                {
                    *id = resources.id(Resource::Char(*id))?;
                }
            }
            Node::Control(Control::Ruby(ruby)) if ruby.option & 4 != 0 => {
                let style = u8::try_from(ruby.style_id_ref)
                    .map_err(|_| invalid("ruby style exceeds u8"))?;
                ruby.style_id_ref = u16::from(
                    u8::try_from(resources.id(Resource::Style(style))?)
                        .map_err(|_| invalid("style exceeds u8"))?,
                );
            }
            Node::Shape(shape) => {
                if let Some(drawing) = shape.drawing_mut() {
                    resources.fill(&mut drawing.fill)?;
                }
            }
            _ => {}
        }
        Ok(())
    })
}
