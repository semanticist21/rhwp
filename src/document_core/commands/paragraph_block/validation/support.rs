use super::{
    reject, Located, ParagraphBlockPathStep as Step, ParagraphBlockValidationError as Error,
    Purpose, SourceNode,
};
use crate::document_core::commands::paragraph_block::RepeatParagraphBlockRequest;
use crate::model::{
    control::{AutoNumberType, Control, Field, FieldType, Parameter},
    image::Picture,
    paragraph::{ColumnBreakType, Paragraph},
    shape::{Caption, CommonObjAttr, ShapeObject},
};

pub(super) fn inspect<'a>(
    paras: &'a [Paragraph],
    request: &RepeatParagraphBlockRequest,
    purpose: Purpose,
) -> Result<Vec<Located<'a>>, Error> {
    let mut scan = Scan {
        caption_owner: None,
        path: vec![],
        nodes: vec![],
        paths: None,
        visited: 0,
        path_bytes: 0,
        request,
        purpose,
    };
    scan.paras(paras)?;
    Ok(scan.nodes)
}

pub(in super::super) fn paths(
    paras: &[Paragraph],
    request: &RepeatParagraphBlockRequest,
    purpose: Purpose,
) -> Result<Vec<Vec<Step>>, Error> {
    let mut scan = Scan {
        caption_owner: None,
        path: vec![],
        nodes: vec![],
        paths: Some(Vec::new()),
        visited: 0,
        path_bytes: 0,
        request,
        purpose,
    };
    scan.paras(paras)?;
    Ok(scan.paths.unwrap())
}

struct Scan<'a, 'r> {
    caption_owner: Option<AutoNumberType>,
    path: Vec<Step>,
    nodes: Vec<Located<'a>>,
    paths: Option<Vec<Vec<Step>>>,
    visited: usize,
    path_bytes: usize,
    request: &'r RepeatParagraphBlockRequest,
    purpose: Purpose,
}
impl<'a> Scan<'a, '_> {
    fn at(
        &mut self,
        step: Step,
        operation: impl FnOnce(&mut Self) -> Result<(), Error>,
    ) -> Result<(), Error> {
        self.visited += 1;
        let limits = self.request.limits;
        if self.visited > limits.max_nodes / self.request.count
            || self.path.len() >= limits.max_depth
        {
            return Err(reject(
                &self.path,
                "budgetOrAddress",
                "owned node/depth budget exceeded",
            ));
        }
        self.path_bytes = self
            .path_bytes
            .checked_add((self.path.len() + 1) * 32 + 64)
            .ok_or_else(|| reject(&self.path, "budgetOrAddress", "path budget overflow"))?;
        if self.path_bytes > limits.max_mapping_bytes / self.request.count {
            return Err(reject(
                &self.path,
                "budgetOrAddress",
                "mapping byte budget exceeded",
            ));
        }
        self.path.push(step);
        if let Some(paths) = &mut self.paths {
            paths.push(self.path.clone());
        }
        let result = operation(self);
        self.path.pop();
        result
    }
    fn keep(&mut self, node: SourceNode<'a>) {
        if self.paths.is_some() {
            return;
        }
        self.nodes.push(Located {
            node,
            path: self.path.clone(),
        });
    }
    fn unsupported(&self, detail: impl Into<String>) -> Error {
        reject(&self.path, "unsupported", detail)
    }
    fn raw_empty(&self, bytes: &[u8], name: &str) -> Result<(), Error> {
        if bytes.is_empty() {
            Ok(())
        } else {
            Err(self.unsupported(format!("uninterpreted {name}")))
        }
    }
    fn common(&self, c: &CommonObjAttr, raw: &[u8]) -> Result<(), Error> {
        self.raw_empty(&c.raw_extra, "common tail")?;
        self.common_raw(raw)
    }
    fn common_raw(&self, raw: &[u8]) -> Result<(), Error> {
        let valid = match raw.len() {
            0 | 36 | 40 => true,
            // Legacy writer omits optional prevent_page_break and writes an
            // empty UTF-16 description length after the 36-byte common header.
            38 => raw[36..] == [0, 0],
            n if n >= 42 => n == 42 + usize::from(u16::from_le_bytes([raw[40], raw[41]])) * 2,
            _ => false,
        };
        if valid {
            Ok(())
        } else {
            Err(self.unsupported("truncated or extended common raw payload"))
        }
    }
    fn paras(&mut self, paras: &'a [Paragraph]) -> Result<(), Error> {
        for (i, p) in paras.iter().enumerate() {
            self.at(Step::Paragraph(i), |s| s.para(p))?;
        }
        Ok(())
    }
    fn para(&mut self, p: &'a Paragraph) -> Result<(), Error> {
        // 글자 스타일(종류 1)은 참조 번호를 바꾸고, 바탕 범위(0)와 형광펜(2)은 원래대로 옮긴다.
        if p.range_tags
            .iter()
            .any(|r| !(r.tag == 0 || matches!(r.tag >> 24, 1 | 2)))
        {
            return Err(self.unsupported("unvalidated paragraph range tags"));
        }
        if p.ctrl_data_records.len()
            > self.request.limits.max_structure_bytes
                / self.request.count
                / std::mem::size_of::<Option<Vec<u8>>>()
        {
            return Err(reject(
                &self.path,
                "budgetOrAddress",
                "CTRL_DATA array budget exceeded",
            ));
        }
        if matches!(
            p.column_type,
            ColumnBreakType::Section | ColumnBreakType::MultiColumn
        ) || p.raw_break_type & 3 != 0
        {
            return Err(self.unsupported("section/multicolumn paragraph boundary"));
        }
        if !(p.raw_header_extra.is_empty()
            || p.raw_header_extra.len() == 10
            || (p.raw_header_extra.len() == 12 && p.raw_header_extra[10..] == [0, 0]))
        {
            return Err(self.unsupported("paragraph raw extension/change tracking"));
        }
        for (index, data) in p.ctrl_data_records.iter().enumerate() {
            let Some(data) = data.as_ref().filter(|data| !data.is_empty()) else {
                continue;
            };
            // 그림과 그리기 개체의 주소만 담긴 제어 데이터는 문서 안의 자원을 참조하지 않는다.
            if let Some(href) = p
                .controls
                .get(index)
                .and_then(crate::document_core::hyperlink::drawing_href)
            {
                if crate::model::image::plain_href_ctrl_data(data).as_deref()
                    == Some(href.replace("\\://", "://").as_str())
                {
                    continue;
                }
            }
            // Same exact name-only ParameterSet as serializer::control. It has
            // no object identity/reference; do not accept additional items/tails.
            let name = match p.controls.get(index) {
                Some(Control::Field(f)) if f.field_type == FieldType::ClickHere => {
                    f.ctrl_data_name.as_deref()
                }
                Some(Control::Bookmark(b)) if self.path.contains(&Step::HeaderFooter) => {
                    Some(b.name.as_str())
                }
                _ => None,
            };
            let supported = name.is_some_and(|name| {
                data.len() >= 12
                    && data[..10] == [0x1b, 2, 1, 0, 0, 0, 0, 0x40, 1, 0]
                    && data.len() == 12 + usize::from(u16::from_le_bytes([data[10], data[11]])) * 2
                    && name.encode_utf16().eq(data[12..]
                        .chunks_exact(2)
                        .map(|b| u16::from_le_bytes([b[0], b[1]])))
            });
            if !supported {
                return Err(self.unsupported("uninterpreted CTRL_DATA payload"));
            }
        }
        self.keep(SourceNode::Paragraph(p));
        for (i, c) in p.controls.iter().enumerate() {
            self.at(Step::Control(i), |s| s.control(c))?;
        }
        Ok(())
    }
    fn caption(
        &mut self,
        caption: Option<&'a Caption>,
        owner: AutoNumberType,
    ) -> Result<(), Error> {
        if let Some(c) = caption {
            let previous = self.caption_owner.replace(owner);
            self.at(Step::Caption, |s| s.paras(&c.paragraphs))?;
            self.caption_owner = previous;
        }
        Ok(())
    }
    fn caption_number(&self, number: &crate::model::control::AutoNumber) -> bool {
        if self.caption_owner != Some(number.number_type) {
            return false;
        }
        // 끼워 넣기는 캡션 문단에 직접 속한 번호와 서식을 함께 옮긴다.
        if self.purpose == Purpose::Import {
            return matches!(
                self.path.as_slice(),
                [.., Step::Caption, Step::Paragraph(_), Step::Control(_)]
            );
        }
        // 반복 채우기는 본문 표·그림의 기본 캡션만 다시 매길 수 있다.
        matches!(
            self.path.as_slice(),
            [
                Step::Paragraph(_),
                Step::Control(_),
                Step::Caption,
                Step::Paragraph(0),
                Step::Control(0)
            ]
        ) && matches!(
            number.number_type,
            AutoNumberType::Table | AutoNumberType::Picture
        ) && number.format == 0
            && !number.superscript
            && [number.prefix_char, number.user_symbol, number.suffix_char] == ['\0'; 3]
    }
    fn picture(&mut self, p: &'a Picture) -> Result<(), Error> {
        self.common(&p.common, &[])?;
        // 한글 12.30은 효과 없는 그림에 테두리 투명도·개체 번호와 효과 플래그 0까지만 쓴다.
        let empty_effects = p.raw_picture_extra.get(5..) == Some(&[0, 0, 0, 0]);
        if !matches!(p.raw_picture_extra.len(), 0 | 5 | 17 | 18) && !empty_effects {
            return Err(self.unsupported("picture raw extension"));
        }
        self.caption(p.caption.as_ref(), AutoNumberType::Picture)
    }
    fn importing_body_control(&self) -> bool {
        self.purpose == Purpose::Import
            && self.request.count == 1
            && matches!(self.path.as_slice(), [Step::Paragraph(_), Step::Control(_)])
    }
    fn header_footer(&mut self, extra: &[u8], paragraphs: &'a [Paragraph]) -> Result<(), Error> {
        // HWPX의 머리말·꼬리말 id는 4바이트 정수다. 그 밖의 알 수 없는 확장 데이터는 넘기지 않는다.
        if !matches!(extra.len(), 0 | 4) {
            return Err(self.unsupported("header/footer extension"));
        }
        self.at(Step::HeaderFooter, |s| s.paras(paragraphs))
    }
    fn control(&mut self, c: &'a Control) -> Result<(), Error> {
        self.keep(SourceNode::Control(c));
        match c {
            Control::Table(t) => {
                let raw = &t.raw_ctrl_data;
                // HWP table headers can end in a zero word after an empty
                // description (#9225). Keep both bytes for HWP serialization.
                if matches!(raw.get(40..), Some([0, 0, 0, 0]))
                    && t.common.description.is_empty()
                    && t.common.raw_extra == [0, 0]
                {
                    self.common_raw(&raw[..42])?;
                } else {
                    self.common(&t.common, raw)?;
                }
                self.raw_empty(&t.raw_table_record_extra, "table record tail")?;
                for (i, cell) in t.cells.iter().enumerate() {
                    self.at(Step::Cell(i), |s| {
                        let raw = &cell.raw_list_extra;
                        // serializer::control::build_cell_list_extra: ordinary
                        // cell = width(4) + nine zero bytes; named cell adds the
                        // fixed property marker, UTF-16 name and zero trailer.
                        let ordinary = raw.len() == 13 && raw[4..].iter().all(|b| *b == 0);
                        let named = raw.len() >= 25
                            && raw[4..15] == [0xff, 0x1b, 2, 1, 0, 0, 0, 0, 0x40, 1, 0]
                            && raw.len()
                                == 25 + usize::from(u16::from_le_bytes([raw[15], raw[16]])) * 2
                            && raw[raw.len() - 8..].iter().all(|b| *b == 0);
                        if !raw.is_empty() && !ordinary && !named {
                            return Err(s.unsupported("cell LIST_HEADER extension"));
                        }
                        s.paras(&cell.paragraphs)
                    })?;
                }
                self.caption(t.caption.as_ref(), AutoNumberType::Table)
            }
            Control::Shape(s) => self.at(Step::Shape, |scan| scan.shape(s)),
            Control::Picture(p) => self.picture(p),
            Control::Equation(e) => {
                self.common(&e.common, &e.raw_ctrl_data)?;
                self.caption(e.caption.as_ref(), AutoNumberType::Equation)
            }
            Control::Field(f) => {
                // Hyperlink commands are inert document data here. Identity and
                // range closure use the same Field path as ClickHere below.
                if !matches!(
                    f.field_type,
                    FieldType::ClickHere
                        | FieldType::Hyperlink
                        | FieldType::Formula
                        | FieldType::CrossRef
                ) || f.raw_type.is_some()
                    || !f.memo_paragraphs.is_empty()
                    || f.memo_index != 0
                    || f.memo_text_direction.is_some()
                {
                    return Err(self.unsupported(
                        "only plain ClickHere/Hyperlink/Formula/CrossRef fields are supported",
                    ));
                }
                if (f.raw_parameters_xml.is_some() || !f.parameters.is_empty())
                    && !plain_field_parameters(f)
                {
                    return Err(self.unsupported("unvalidated field parameters"));
                }
                Ok(())
            }
            Control::SectionDef(_) => Err(self.unsupported("SectionDef")),
            Control::ColumnDef(_) => Err(self.unsupported("ColumnDef")),
            Control::Header(h) if self.importing_body_control() => {
                self.header_footer(&h.raw_ctrl_extra, &h.paragraphs)
            }
            Control::Footer(f) if self.importing_body_control() => {
                self.header_footer(&f.raw_ctrl_extra, &f.paragraphs)
            }
            Control::PageNumberPos(_) if self.importing_body_control() => Ok(()),
            Control::Header(_) => Err(self.unsupported("Header")),
            Control::Footer(_) => Err(self.unsupported("Footer")),
            // 한컴 문서 끼워 넣기는 각주·미주를 함께 옮긴다. 번호는 넣은 뒤 문서 차례로 다시 매긴다.
            Control::Footnote(n) => self.at(Step::Note, |s| s.paras(&n.paragraphs)),
            Control::Endnote(n) => self.at(Step::Note, |s| s.paras(&n.paragraphs)),
            // 머리말·꼬리말 안에서는 현재 쪽과 전체 쪽 수 자동 번호도 허용한다.
            Control::AutoNumber(a)
                if matches!(
                    a.number_type,
                    AutoNumberType::Page | AutoNumberType::TotalPage
                ) && self.path.contains(&Step::HeaderFooter) =>
            {
                Ok(())
            }
            Control::AutoNumber(a)
                if matches!(
                    a.number_type,
                    AutoNumberType::Footnote | AutoNumberType::Endnote
                ) || self.caption_number(a) =>
            {
                Ok(())
            }
            Control::AutoNumber(_) => Err(self.unsupported("AutoNumber")),
            Control::NewNumber(_) => Err(self.unsupported("NewNumber")),
            Control::PageNumberPos(_) => Err(self.unsupported("PageNumberPos")),
            // 점 책갈피는 이름만 담고 있다. 머리말·꼬리말 문단과 함께 한 번만 옮긴다.
            Control::Bookmark(b)
                if !b.name.is_empty() && self.path.contains(&Step::HeaderFooter) =>
            {
                Ok(())
            }
            Control::Bookmark(_) => Err(self.unsupported("Bookmark")),
            Control::IndexMark(_) => Err(self.unsupported("IndexMark")),
            Control::PageNumCtrl(_) => Err(self.unsupported("PageNumCtrl")),
            Control::Hyperlink(_) => Err(self.unsupported("Hyperlink")),
            // 덧말·글자 겹치기는 스타일·글자 모양만 가리키고, 자원 수집과 번호 옮김이 그 참조를 맡는다.
            Control::Ruby(_) | Control::CharOverlap(_) => Ok(()),
            Control::PageHide(_) => Err(self.unsupported("PageHide")),
            Control::HiddenComment(_) => Err(self.unsupported("HiddenComment")),
            Control::Form(_) => Err(self.unsupported("Form")),
            Control::Unknown(_) => Err(self.unsupported("Unknown")),
        }
    }
    fn shape(&mut self, shape: &'a ShapeObject) -> Result<(), Error> {
        self.keep(SourceNode::Shape(shape));
        self.common(shape.common(), &[])?;
        match shape {
            ShapeObject::Chart(_) => return Err(self.unsupported("Chart")),
            ShapeObject::Ole(_) => return Err(self.unsupported("Ole")),
            ShapeObject::Group(g) => {
                for (i, child) in g.children.iter().enumerate() {
                    self.at(Step::GroupChild(i), |s| s.shape(child))?;
                }
                return self.caption(g.caption.as_ref(), AutoNumberType::Picture);
            }
            ShapeObject::Picture(p) => return self.picture(p),
            ShapeObject::Line(l) => {
                if let Some(c) = &l.connector {
                    self.raw_empty(&c.raw_trailing, "connector tail")?;
                }
            }
            ShapeObject::Polygon(p) => self.raw_empty(&p.raw_trailing, "polygon tail")?,
            ShapeObject::Rectangle(_)
            | ShapeObject::Ellipse(_)
            | ShapeObject::Arc(_)
            | ShapeObject::Curve(_) => {}
        }
        if let Some(d) = shape.drawing() {
            if let Some(t) = &d.text_box {
                self.at(Step::TextBox, |s| {
                    // #1058 serializer contract: reserved(8) + editable(4) +
                    // field-name flag(1). Accept the ordinary all-zero default,
                    // not arbitrary 13-byte data or named/form extensions.
                    // Keep the bytes intact; HWP export writes this default for
                    // HWPX-origin textboxes too, so reopen must remain supported.
                    if !t.raw_list_header_extra.is_empty()
                        && t.raw_list_header_extra.as_slice() != [0u8; 13]
                    {
                        return Err(s.unsupported("uninterpreted textbox LIST_HEADER tail"));
                    }
                    s.paras(&t.paragraphs)
                })?;
            }
            self.caption(d.caption.as_ref(), AutoNumberType::Picture)?;
        }
        Ok(())
    }
}

/// HWPX의 매개변수는 명령과 같은 값만 허용한다. 원본 XML에 다른 참조가 남아 있으면 옮기지 않는다.
fn plain_field_parameters(field: &Field) -> bool {
    if field
        .parameters
        .name
        .as_deref()
        .is_some_and(|name| !name.is_empty())
        || field
            .raw_parameters_xml
            .as_ref()
            .is_some_and(|raw| raw != &field.parameters.render_xml("parameters"))
    {
        return false;
    }
    if field.field_type == FieldType::CrossRef {
        // 상호 참조의 대상은 Command와 RefPath에만 있다. 다른 매개변수나 중첩 자료를 조용히 옮기지 않는다.
        let mut seen = std::collections::BTreeSet::new();
        for item in &field.parameters.items {
            let key = match item {
                Parameter::Integer {
                    name: Some(n),
                    value: 0,
                } if n == "Prop" => n,
                Parameter::Boolean { name: Some(n), .. }
                    if matches!(n.as_str(), "Fiexde" | "RefHyperLink") =>
                {
                    n
                }
                Parameter::String {
                    name: Some(n),
                    value,
                    preserve_space: false,
                } => match n.as_str() {
                    "Command" if value == &field.command => n,
                    "RefPath" if value.ends_with(';') && field.command.starts_with(value) => n,
                    "RefType" | "RefContentType" | "RefOpenType"
                        if value.bytes().all(|b| b.is_ascii_uppercase() || b == b'_') =>
                    {
                        n
                    }
                    _ => return false,
                },
                _ => return false,
            };
            if !seen.insert(key.as_str()) {
                return false;
            }
        }
        return seen.contains("Command") && seen.contains("RefPath");
    }
    if field.field_type == FieldType::Formula {
        let Some((formula, format, result)) =
            crate::document_core::table_calc::split_formula_command(&field.command)
        else {
            return false;
        };
        let mut canonical = Field::default();
        crate::document_core::commands::table_formula::set_formula_command(
            &mut canonical,
            formula,
            format,
            result,
        );
        return canonical.parameters.items == field.parameters.items;
    }
    if !matches!(
        field.field_type,
        FieldType::Hyperlink | FieldType::ClickHere
    ) {
        return false;
    }
    let [command, extra @ ..] = field.parameters.items.as_slice() else {
        return false;
    };
    if !matches!(command, Parameter::String{name: Some(name), value, preserve_space:false} if name=="Command" && value==&field.command)
    {
        return false;
    }
    // 누름틀은 명령 하나만 받는다. 하이퍼링크는 명령 안의 설명과 같은 ToolTip 하나까지 받고
    // 그 밖의 자료는 이전과 같이 거절한다.
    if !extra.is_empty()
        && !(field.field_type == FieldType::Hyperlink
            && matches!(extra,[Parameter::String{name: Some(name), value,preserve_space:false}] if name=="ToolTip" && crate::model::hyperlink::tooltip(&field.command).as_ref()==Some(value)))
    {
        return false;
    }
    true
}
