//! XML 서식의 그룹에 속한 표 행들과 연결된 Instance 노드를 함께 반복·삭제한다.
mod binding;

use self::binding::{stored_paths, Binding, Group};
use crate::document_core::DocumentCore;
use crate::error::HwpError;
use crate::model::control::{Control, Field, FormObject, FormType, Parameter};
use crate::model::document::Document;
use crate::model::identity::{
    used_instance_ids,
    walk::{walk, walk_ref, Node, RefNode},
    Allocator,
};
use crate::model::table::{Cell, Table};
use crate::model::xml_template::Part;
use crate::storage::Unbounded;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

fn invalid() -> HwpError {
    HwpError::InvalidField("이 위치에서 XML 필드 그룹을 편집할 수 없습니다.".into())
}

fn part_text(doc: &Document, part: Part) -> Option<String> {
    let bytes = part.read(doc).ok()??;
    let mut words = bytes.chunks_exact(2);
    let utf16 = words
        .by_ref()
        .map(|w| u16::from_le_bytes([w[0], w[1]]))
        .collect::<Vec<_>>();
    if !words.remainder().is_empty() {
        return None;
    }
    String::from_utf16(&utf16).ok()
}

fn field(cell: &Cell) -> Option<&FormObject> {
    let [p] = &cell.paragraphs[..] else {
        return None;
    };
    let [Control::Form(f)] = &p.controls[..] else {
        return None;
    };
    (f.form_type == FormType::Edit && p.text.trim_matches(['\u{fffc}', '\r']).is_empty())
        .then_some(f)
}

fn field_parameters(raw: &str, command: &str) -> Option<String> {
    use quick_xml::events::Event;
    let mut reader = quick_xml::Reader::from_str(raw);
    while let Ok(event) = reader.read_event() {
        match event {
            Event::Start(start)
                if start.local_name().as_ref() == "stringParam"
                    && start
                        .attributes()
                        .flatten()
                        .any(|a| a.key.as_ref() == "name" && a.value.as_ref() == "Command") =>
            {
                let range = reader.read_to_end(start.name()).ok()?;
                let mut changed = raw.to_string();
                changed.replace_range(
                    range.start as usize..range.end as usize,
                    &quick_xml::escape::escape(command),
                );
                return Some(changed);
            }
            Event::Eof => break,
            _ => {}
        }
    }
    None
}

fn set_field_command(field: &mut Field, command: &str, raw: Option<&String>) {
    field.command = command.to_owned();
    for param in &mut field.parameters.items {
        if let Parameter::String {
            name: Some(name),
            value,
            ..
        } = param
        {
            if name == "Command" {
                *value = command.to_owned();
            }
        }
    }
    field.raw_parameters_xml = raw.cloned();
}

fn visit_controls(doc: &Document, mut visit: impl FnMut(&Control)) {
    let mut collect = |n: RefNode| {
        if let RefNode::Control(control) = n {
            visit(control);
        }
        Ok(())
    };
    for section in &doc.sections {
        let _ = walk_ref(&section.paragraphs, &Unbounded, &mut collect);
        for master in &section.section_def.master_pages {
            let _ = walk_ref(&master.paragraphs, &Unbounded, &mut collect);
        }
    }
}

fn control_binding(c: &Control) -> Option<(&str, Option<&str>)> {
    let pair = match c {
        Control::Form(f) => (f.properties.get("Command")?.as_str(), None),
        Control::Field(f) => (f.command.as_str(), f.raw_parameters_xml.as_deref()),
        _ => return None,
    };
    (pair.0.contains("XML:set:") && Binding::xml_set(pair.0).is_some()).then_some(pair)
}

struct RowGroup {
    group: Group,
    exact: BTreeMap<u32, Vec<usize>>,
    instance: String,
    /// 그룹의 입력 칸이 놓인 행들. 이 행들을 통째로 반복하거나 지운다.
    rows: Range<u16>,
    row: u16,
    col: u16,
}

impl RowGroup {
    fn find(doc: &Document, table: &Table, index: usize) -> Option<Self> {
        let cell = table.cells.get(index)?;
        let selected = Binding::parse(field(cell)?.properties.get("Command")?)?;
        let schema = part_text(doc, Part::Schema)?;
        let instance = part_text(doc, Part::Instance)?;
        let mut ids = BTreeMap::new();
        let mut valid = true;
        visit_controls(doc, |c| {
            if let Some((cmd, _)) = control_binding(c) {
                if let Some(b) = Binding::parse(cmd) {
                    if ids.insert(b.id, (!b.missing).then_some(b.path)).is_some() {
                        valid = false;
                    }
                } else {
                    valid = false;
                }
            }
        });
        if !valid {
            return None;
        }
        let exact = stored_paths(&instance, &ids)?;
        let selected = selected.resolve(&exact)?;
        let group = Group::find(&schema, &instance, &selected.path)?;
        let bottom = |c: &Cell| c.row.saturating_add(c.row_span.max(1));
        let own_path = |c: &Cell| {
            let command = field(c)?.properties.get("Command")?;
            let path = Binding::parse(command)?.resolve(&exact)?.path;
            path.starts_with(&group.path).then_some(path)
        };
        let mut paths = Vec::new();
        let mut rows = cell.row..cell.row;
        for other in &table.cells {
            if let Some(path) = own_path(other) {
                rows = rows.start.min(other.row)..rows.end.max(bottom(other));
                paths.push(path);
            }
        }
        // 이 행들에는 그룹의 입력 칸과 글만 든 이름표 칸만 있고, 행 밖으로 걸친 칸이 없어야 한다.
        for other in &table.cells {
            if other.row >= rows.end || bottom(other) <= rows.start {
                continue;
            }
            let copyable = match own_path(other) {
                Some(_) => !other.cell_protect(),
                None => other.paragraphs.iter().all(|p| p.controls.is_empty()),
            };
            if !copyable || other.row < rows.start || bottom(other) > rows.end {
                return None;
            }
        }
        paths.sort_unstable();
        let mut leaves = group.leaves.clone();
        leaves.sort_unstable();
        if paths != leaves {
            return None;
        }
        Some(Self {
            group,
            exact,
            instance,
            rows,
            row: cell.row,
            col: cell.col,
        })
    }
}

impl DocumentCore {
    pub fn xml_form_group_actions_native(&self, s: usize, p: usize, t: usize, cell: usize) -> u8 {
        let Ok(table) = self.resolve_table_by_path(s, p, &[(t, 0, 0)]) else {
            return 0;
        };
        let Some(row) = RowGroup::find(&self.document, table, cell) else {
            return 0;
        };
        u8::from(row.group.count < row.group.max) | (u8::from(row.group.count > row.group.min) << 1)
    }

    pub fn edit_xml_form_group_native(
        &mut self,
        s: usize,
        p: usize,
        t: usize,
        cell: usize,
        repeat: bool,
    ) -> Result<usize, HwpError> {
        let table = self.resolve_table_by_path(s, p, &[(t, 0, 0)])?;
        let RowGroup {
            group,
            exact,
            mut instance,
            rows,
            row,
            col,
        } = RowGroup::find(&self.document, table, cell).ok_or_else(invalid)?;
        if (repeat && group.count >= group.max) || (!repeat && group.count <= group.min) {
            return Err(invalid());
        }

        let height = rows.end - rows.start;
        // 먼저 문서 전체의 참조와 이름을 확인한다. 한 행 밖의 연결을 끊고 부분 성공하지 않는다.
        let mut ids = BTreeSet::new();
        let mut names = BTreeSet::new();
        let mut paths = BTreeSet::new();
        let mut changes = BTreeMap::new();
        let mut ambiguous = false;
        let mut max_order = 0i32;
        let order = |form: &FormObject| {
            form.properties
                .get("TabOrder")
                .and_then(|s| s.parse::<i32>().ok())
        };
        let mut row_orders = table
            .cells
            .iter()
            .filter(|c| rows.contains(&c.row))
            .filter_map(field)
            .filter_map(order)
            .collect::<Vec<_>>();
        row_orders.sort_unstable();
        visit_controls(&self.document, |control| {
            if let Control::Form(f) = control {
                names.insert(f.name.clone());
                max_order = max_order.max(order(f).unwrap_or_default());
            }
            if let Some((command, raw)) = control_binding(control) {
                if let Some(b) = Binding::parse(command).and_then(|b| b.resolve(&exact)) {
                    if !ids.insert(b.id) || !paths.insert(b.path.clone()) {
                        ambiguous = true;
                    }
                    let shifted = group.shifted(&b.path, repeat);
                    if shifted.is_some() || b.missing {
                        let command = b.command(b.id, shifted.as_deref().unwrap_or(&b.path));
                        let changed_raw = raw.and_then(|s| field_parameters(s, &command));
                        if raw.is_some() && changed_raw.is_none() {
                            ambiguous = true;
                        }
                        changes.insert(b.id, (command, changed_raw));
                    }
                } else {
                    ambiguous = true;
                }
            }
        });
        if ambiguous
            || paths
                .iter()
                .filter(|path| path.starts_with(&group.path))
                .count()
                != group.leaves.len()
        {
            return Err(invalid());
        }
        let width = i32::try_from(group.leaves.len()).map_err(|_| invalid())?;
        if max_order.checked_add(width).is_none() {
            return Err(invalid());
        }
        let contiguous = row_orders.len() == width as usize
            && row_orders
                .windows(2)
                .all(|w| w[0].checked_add(1) == Some(w[1]));
        let boundary = row_orders.last().copied().unwrap_or_default();
        let mut copy_orders = BTreeSet::new();
        let mut next = table.clone();
        // 행을 하나씩 넣고 지우는 셈은 여러 행에 걸친 칸의 높이를 세지 않는다. 일반 행 편집처럼 행 합 위의 여유분만
        // 지켜 표 높이를 다시 적는다.
        let surplus = table.row_height_surplus(&[]);
        if repeat {
            let mut copied = table
                .cells
                .iter()
                .filter(|c| rows.contains(&c.row))
                .cloned()
                .collect::<Vec<_>>();
            let mut allocator = Allocator {
                used: used_instance_ids(&self.document),
                next: 1,
            };
            let mut xml_ids = Allocator { used: ids, next: 1 };
            let mut index = 0;
            for c in &mut copied {
                super::clone_identity::reidentify_with_allocator(
                    &mut c.paragraphs,
                    &mut allocator,
                )?;
                let form = c
                    .paragraphs
                    .first_mut()
                    .and_then(|p| p.controls.first_mut());
                let Some(Control::Form(f)) = form else {
                    // 이름표 칸은 글을 그대로 베낀다. 셀 필드 이름은 행을 넣을 때처럼 비워 겹치지 않게 한다.
                    c.field_name = None;
                    continue;
                };
                let b = Binding::parse(&f.properties["Command"])
                    .and_then(|b| b.resolve(&exact))
                    .ok_or_else(invalid)?;
                let mut path = b.path.clone();
                path[group.path.len() - 1] += 1;
                let id = xml_ids.id()?;
                copy_orders.insert(id);
                let command = b.command(id, &path);
                let tab = if contiguous {
                    order(f).unwrap() + width
                } else {
                    max_order + 1 + index
                };
                index += 1;
                f.properties.insert("TabOrder".into(), tab.to_string());
                f.properties.insert("Command".into(), command);
                let base = f.name.clone();
                let mut i = 1u32;
                loop {
                    let name = format!("{base}{i}");
                    if names.insert(name.clone()) {
                        f.name = name;
                        break;
                    }
                    i = i.checked_add(1).ok_or_else(invalid)?;
                }
            }
            // 행마다 바로 아래에 행을 넣고, 그 구간을 원래 묶음과 베낀 묶음으로 채운다. 셀 영역은
            // 묶음 뒤에 묶음 높이만큼 끼운 것처럼 옮긴다.
            let mut zones = next.zones.clone();
            for zone in &mut zones {
                for row in [&mut zone.start_row, &mut zone.end_row] {
                    *row = row.saturating_add(if *row >= rows.end { height } else { 0 });
                }
            }
            for i in 0..height {
                next.insert_row(rows.start + 2 * i, true)
                    .map_err(HwpError::RenderError)?;
            }
            let block = rows.start..rows.end + height;
            next.cells.retain(|c| !block.contains(&c.row));
            next.cells.extend(
                table
                    .cells
                    .iter()
                    .filter(|c| rows.contains(&c.row))
                    .cloned(),
            );
            next.cells.extend(copied.into_iter().map(|mut c| {
                c.row += height;
                c
            }));
            next.cells.sort_by_key(|c| (c.row, c.col));
            next.zones = zones;
            next.rebuild_row_sizes();
            next.rebuild_grid();
            let duplicate = instance[group.range.clone()].to_owned();
            instance.insert_str(group.range.end, &duplicate);
        } else {
            for _ in rows.clone() {
                next.delete_row(rows.start).map_err(HwpError::RenderError)?;
            }
            instance.replace_range(group.range, "");
        }
        next.sync_ctrl_height_from_rows(&[], surplus);
        let caret = next
            .cell_index_at(
                (row + if repeat { height } else { 0 }).min(next.row_count - 1),
                col,
            )
            .ok_or_else(invalid)?;
        let bytes: Vec<u8> = instance.encode_utf16().flat_map(u16::to_le_bytes).collect();
        Part::Instance
            .write(&mut self.document, &bytes)
            .map_err(HwpError::InvalidField)?;
        *self.get_table_mut(s, p, t)? = next;
        let mut dirty = vec![s];
        for (i, section) in self.document.sections.iter_mut().enumerate() {
            let mut touched = false;
            let mut rewrite = |node: &mut Node| {
                if let Node::Control(Control::Form(f)) = node {
                    let id = f
                        .properties
                        .get("Command")
                        .and_then(|c| Binding::parse(c))
                        .map(|b| b.id);
                    if contiguous && !id.is_some_and(|id| copy_orders.contains(&id)) {
                        if let Some(old) = order(f).filter(|n| *n > boundary) {
                            let new = if repeat { old + width } else { old - width };
                            f.properties.insert("TabOrder".into(), new.to_string());
                            touched = true;
                        }
                    }
                    if let Some(id) = id {
                        if let Some((command, _)) = changes.get(&id) {
                            f.properties.insert("Command".into(), command.clone());
                            touched = true;
                        }
                    }
                }
                if let Node::Control(Control::Field(f)) = node {
                    if let Some(b) = Binding::parse(&f.command) {
                        if let Some((command, raw)) = changes.get(&b.id) {
                            set_field_command(f, command, raw.as_ref());
                            touched = true;
                        }
                    }
                }
                Ok(())
            };
            walk(&mut section.paragraphs, &mut rewrite)?;
            for m in &mut section.section_def.master_pages {
                walk(&mut m.paragraphs, &mut rewrite)?;
            }
            if touched && i != s {
                dirty.push(i);
            }
        }
        for i in dirty {
            self.document.sections[i].raw_stream = None;
            self.recompose_section(i);
        }
        self.paginate_if_needed();
        Ok(caret)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 빈 문서에서 만든 2×2 재료 양식. 상용 문서의 내용이나 파일을 사용하지 않는다.
    const FORM: &[u8] = include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/xml-form-group.hwpx"
    ));

    fn check(core: &DocumentCore, rows: usize) {
        let table = core.resolve_table_by_path(0, 0, &[(2, 0, 0)]).unwrap();
        assert_eq!(usize::from(table.row_count), rows);
        let instance = part_text(&core.document, Part::Instance).unwrap();
        let parsed = roxmltree::Document::parse(&instance).unwrap();
        assert_eq!(
            parsed
                .root_element()
                .children()
                .filter(|n| n.attribute("Name") == Some("내역"))
                .count(),
            rows
        );
        let summary = core.document.sections[0]
            .paragraphs
            .iter()
            .flat_map(|p| &p.controls)
            .find_map(|c| match c {
                Control::Field(f) if f.command.starts_with("Clickhere:set:") => Some(f),
                _ => None,
            })
            .unwrap();
        let summary_binding = Binding::parse(&summary.command).unwrap();
        assert_eq!(summary_binding.path, vec![rows + 1]);
        assert_eq!(summary_binding.id, 7452);
        assert!(summary
            .command
            .starts_with("Clickhere:set:23:Direction:wstring:2:합계  "));
        if let Some(raw) = &summary.raw_parameters_xml {
            assert!(raw.contains(&summary.command));
        }
        let mut names = BTreeSet::new();
        let mut ids = BTreeSet::new();
        for row in 0..rows {
            for col in 0..2 {
                let form =
                    field(&table.cells[table.cell_index_at(row as u16, col as u16).unwrap()])
                        .unwrap();
                let b = Binding::parse(&form.properties["Command"]).unwrap();
                assert_eq!(b.path, vec![row + 1, col + 1]);
                assert!(ids.insert(b.id));
                assert!(names.insert(form.name.clone()));
                let node = parsed
                    .root_element()
                    .children()
                    .filter(|n| n.is_element())
                    .nth(row)
                    .unwrap()
                    .children()
                    .filter(|n| n.is_element())
                    .nth(col)
                    .unwrap();
                assert_eq!(form.text, node.text().unwrap_or_default());
                assert_eq!(form.properties["TabOrder"], (row * 2 + col + 1).to_string());
            }
        }
    }

    #[test]
    fn repeat_delete_and_undo_survive_both_formats() {
        let mut core = DocumentCore::from_bytes(FORM).unwrap();
        check(&core, 2);
        let original = core.save_snapshot_native();
        assert_eq!(core.xml_form_group_actions_native(0, 0, 2, 1), 3);
        let copied = core.edit_xml_form_group_native(0, 0, 2, 1, true).unwrap();
        check(&core, 3);
        for bytes in [
            core.export_hwp_native().unwrap(),
            core.export_hwpx_native().unwrap(),
        ] {
            let mut opened = DocumentCore::from_bytes(&bytes).unwrap();
            check(&opened, 3);
            opened
                .edit_xml_form_group_native(0, 0, 2, copied, false)
                .unwrap();
            check(&opened, 2);
            opened
                .edit_xml_form_group_native(0, 0, 2, 1, false)
                .unwrap();
            assert_eq!(opened.xml_form_group_actions_native(0, 0, 2, 0), 1);
            let saved = part_text(&opened.document, Part::Instance);
            assert!(opened
                .edit_xml_form_group_native(0, 0, 2, 0, false)
                .is_err());
            assert_eq!(part_text(&opened.document, Part::Instance), saved);
        }
        core.restore_snapshot_native(original).unwrap();
        check(&core, 2);
    }

    #[test]
    fn mac_saved_ids_must_match_every_instance_leaf_before_editing() {
        let mut core = DocumentCore::from_bytes(FORM).unwrap();
        // 같은 자작 파일을 한글 12.30으로 다시 저장한 실제 말단 노드 간격이다.
        let base = 7452 - 29;
        let table = core.get_table_mut(0, 0, 2).unwrap();
        for (i, offset) in [0, 6, 17, 23].into_iter().enumerate() {
            let Control::Form(f) = &mut table.cells[i].paragraphs[0].controls[0] else {
                panic!()
            };
            let set = format!("XNodeID:uint:{} XPath:wstring:0: ", base + offset);
            f.properties.insert(
                "Command".to_owned(),
                format!("XML:set:{}:{set} FormObject:set:0: ", set.len()),
            );
        }
        for p in &mut core.document.sections[0].paragraphs {
            for c in &mut p.controls {
                if let Control::Field(f) = c {
                    let set = "XNodeID:uint:7452 XPath:wstring:0: ";
                    let cmd = format!(
                        "Clickhere:set:23:Direction:wstring:2:합계  XML:set:{}:{set} ",
                        set.len()
                    );
                    let raw = f
                        .raw_parameters_xml
                        .as_deref()
                        .and_then(|s| field_parameters(s, &cmd));
                    set_field_command(f, &cmd, raw.as_ref());
                }
            }
        }
        assert_eq!(core.xml_form_group_actions_native(0, 0, 2, 0), 3);
        let snapshot = core.save_snapshot_native();
        core.edit_xml_form_group_native(0, 0, 2, 0, true).unwrap();
        check(&core, 3);
        for bytes in [
            core.export_hwp_native().unwrap(),
            core.export_hwpx_native().unwrap(),
        ] {
            let opened = DocumentCore::from_bytes(&bytes).unwrap();
            check(&opened, 3);
        }
        core.restore_snapshot_native(snapshot).unwrap();
        let table = core.get_table_mut(0, 0, 2).unwrap();
        let Control::Form(f) = &mut table.cells[3].paragraphs[0].controls[0] else {
            panic!()
        };
        let command = f.properties.get_mut("Command").unwrap();
        *command = command.replace("7446", "7445");
        assert_eq!(core.xml_form_group_actions_native(0, 0, 2, 0), 0);
        assert!(core.edit_xml_form_group_native(0, 0, 2, 0, false).is_err());
    }

    /// 2×2 양식의 그룹마다 둘째 입력 칸을 아래 행으로 내리고 그 앞에 이름표 칸을 둔다(그룹마다 두 행).
    fn two_row_groups(core: &mut DocumentCore) {
        let table = core.get_table_mut(0, 0, 2).unwrap();
        let heights = [1000, 1700];
        let mut cells = Vec::new();
        for group in 0..2u16 {
            for col in 0..2u16 {
                let mut c = table.cells[table.cell_index_at(group, col).unwrap()].clone();
                c.row = group * 2 + col;
                c.col = 1;
                c.height = heights[usize::from(col)];
                let mut label = c.clone();
                label.col = 0;
                label.paragraphs = vec![Default::default()];
                label.paragraphs[0].text = ["이름", "수량"][usize::from(col)].into();
                cells.extend([label, c]);
            }
        }
        table.cells = cells;
        table.row_count = 4;
        table.common.height = 5400;
        table.rebuild_row_sizes();
        table.rebuild_grid();
    }

    fn two_row_state(core: &DocumentCore) -> Vec<(String, Vec<usize>, String, u32)> {
        let table = core.resolve_table_by_path(0, 0, &[(2, 0, 0)]).unwrap();
        assert_eq!(table.cells.len(), usize::from(table.row_count) * 2);
        (0..table.row_count)
            .map(|row| {
                let cell = &table.cells[table.cell_index_at(row, 1).unwrap()];
                let form = field(cell).unwrap();
                let label = &table.cells[table.cell_index_at(row, 0).unwrap()];
                (
                    label.paragraphs[0].text.clone(),
                    Binding::parse(&form.properties["Command"]).unwrap().path,
                    form.properties["TabOrder"].clone(),
                    cell.height,
                )
            })
            .collect()
    }

    #[test]
    fn a_group_over_two_rows_with_labels_repeats_and_deletes_as_a_block() {
        let mut core = DocumentCore::from_bytes(FORM).unwrap();
        two_row_groups(&mut core);
        let rows = |groups: usize| {
            (0..groups * 2)
                .map(|row| {
                    (
                        ["이름", "수량"][row % 2].to_owned(),
                        vec![row / 2 + 1, row % 2 + 1],
                        (row + 1).to_string(),
                        [1000, 1700][row % 2],
                    )
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(two_row_state(&core), rows(2));
        // 첫 그룹의 어느 입력 칸에서나 켜지고 이름표 칸에서는 켜지지 않는다.
        for (cell, actions) in [(0, 0), (1, 3), (2, 0), (3, 3)] {
            assert_eq!(core.xml_form_group_actions_native(0, 0, 2, cell), actions);
        }
        let copied = core.edit_xml_form_group_native(0, 0, 2, 3, true).unwrap();
        assert_eq!(two_row_state(&core), rows(3));
        let table = core.resolve_table_by_path(0, 0, &[(2, 0, 0)]).unwrap();
        assert_eq!((table.cells[copied].row, table.cells[copied].col), (3, 1));
        assert_eq!(table.common.height, 8100);
        let names = table
            .cells
            .iter()
            .filter_map(field)
            .map(|f| f.name.clone())
            .collect::<BTreeSet<_>>();
        assert_eq!(names.len(), 6);
        for bytes in [
            core.export_hwp_native().unwrap(),
            core.export_hwpx_native().unwrap(),
        ] {
            let mut opened = DocumentCore::from_bytes(&bytes).unwrap();
            assert_eq!(two_row_state(&opened), rows(3));
            opened
                .edit_xml_form_group_native(0, 0, 2, copied, false)
                .unwrap();
            assert_eq!(two_row_state(&opened), rows(2));
        }
    }

    #[test]
    fn a_cell_across_two_groups_or_a_control_in_a_label_blocks_the_edit() {
        for case in 0..2 {
            let mut core = DocumentCore::from_bytes(FORM).unwrap();
            two_row_groups(&mut core);
            let table = core.get_table_mut(0, 0, 2).unwrap();
            if case == 0 {
                // 첫 그룹의 둘째 이름표가 다음 그룹까지 걸친다.
                table.cells[2].row_span = 2;
                table.cells.remove(4);
                table.rebuild_row_sizes();
                table.rebuild_grid();
            } else {
                // 묶이지 않은 양식 개체라 묶음 번호가 겹쳐서 막히지는 않는다.
                let mut control = table.cells[1].paragraphs[0].controls[0].clone();
                let Control::Form(f) = &mut control else {
                    panic!()
                };
                f.properties.remove("Command");
                table.cells[0].paragraphs[0].controls.push(control);
            }
            let rows = format!("{:?}", core.get_table_mut(0, 0, 2).unwrap().cells);
            let before = part_text(&core.document, Part::Instance);
            for repeat in [false, true] {
                assert!(core.edit_xml_form_group_native(0, 0, 2, 1, repeat).is_err());
            }
            assert_eq!(part_text(&core.document, Part::Instance), before);
            let table = core.get_table_mut(0, 0, 2).unwrap();
            assert_eq!(format!("{:?}", table.cells), rows);
        }
    }

    #[test]
    fn a_label_merged_over_the_block_keeps_the_table_height() {
        // 이름표의 높이가 두 행의 합(2700)과 같을 때와 더 클 때.
        for label in [2700, 5000] {
            let mut core = DocumentCore::from_bytes(FORM).unwrap();
            two_row_groups(&mut core);
            let table = core.get_table_mut(0, 0, 2).unwrap();
            table.cells.retain(|c| c.col == 1 || c.row % 2 == 0);
            for c in table.cells.iter_mut().filter(|c| c.col == 0) {
                c.row_span = 2;
                c.height = label;
            }
            table.common.height = label * 2;
            table.rebuild_row_sizes();
            table.rebuild_grid();
            let at = table.cell_index_at(1, 1).unwrap();
            let height =
                |core: &mut DocumentCore| core.get_table_mut(0, 0, 2).unwrap().common.height;
            let copied = core.edit_xml_form_group_native(0, 0, 2, at, true).unwrap();
            assert_eq!(height(&mut core), label * 3);
            core.edit_xml_form_group_native(0, 0, 2, copied, false)
                .unwrap();
            assert_eq!(height(&mut core), label * 2);
            core.edit_xml_form_group_native(0, 0, 2, at, false).unwrap();
            assert_eq!(height(&mut core), label);
        }
    }

    #[test]
    fn a_label_without_paragraphs_or_with_a_cell_name_is_copied() {
        let mut core = DocumentCore::from_bytes(FORM).unwrap();
        two_row_groups(&mut core);
        let table = core.get_table_mut(0, 0, 2).unwrap();
        table.cells[0].paragraphs.clear();
        table.cells[2].field_name = Some("성명".into());
        core.edit_xml_form_group_native(0, 0, 2, 1, true).unwrap();
        let table = core.get_table_mut(0, 0, 2).unwrap();
        assert_eq!(table.row_count, 6);
        let named = table.cells.iter().filter(|c| c.field_name.is_some());
        assert_eq!(named.count(), 1);
    }

    #[test]
    fn regular_cells_and_unbound_rows_stay_intact() {
        let mut core = DocumentCore::from_bytes(FORM).unwrap();
        core.get_table_mut(0, 0, 2).unwrap().cells[1].set_cell_protect(true);
        assert_eq!(core.xml_form_group_actions_native(0, 0, 2, 0), 0);
        assert!(core.edit_xml_form_group_native(0, 0, 2, 0, false).is_err());
        core.get_table_mut(0, 0, 2).unwrap().cells[1].set_cell_protect(false);
        let table = core.get_table_mut(0, 0, 2).unwrap();
        let Control::Form(f) = &mut table.cells[1].paragraphs[0].controls[0] else {
            panic!()
        };
        f.properties.remove("Command");
        let before = part_text(&core.document, Part::Instance);
        assert_eq!(core.xml_form_group_actions_native(0, 0, 2, 0), 0);
        assert!(core.edit_xml_form_group_native(0, 0, 2, 0, true).is_err());
        assert_eq!(part_text(&core.document, Part::Instance), before);
    }
}
