//! 표 계산식 필드 — 계산식·쉬운 계산식·블록 계산식의 식 보존과 다시 계산
//!
//! 한/글 12.30은 계산 결과를 일반 글이 아니라 셀의 FORMULA 필드로 남긴다. 표의 아무 셀이나
//! 고치면 커서가 그 셀에 있는 채로 그 표의 계산식을 모두 다시 계산했다(어느 식도 참조하지 않는
//! 셀에 한 글자를 치자 모든 결과가 바뀌었다). 뒤 셀의 계산식을 앞 셀이 참조해도(A9 `=B10+0`,
//! B10 `=A10*2`) 바뀐 값을 썼다. 한/글 도움말은 손으로 고친 결과를 그 식이 쓰는 셀이 바뀔 때까지
//! 다시 계산하지 않는다고 한다(`table/calculation/calculation.htm` 계산식 다시 계산).

use std::collections::{HashMap, HashSet};

use super::super::DocumentCore;
use super::table_ops::parse_cell_number;
use crate::document_core::queries::field_query::{
    insert_field_in_para, raw_slot_gaps, remove_field_control_in_para, spanning_formulas,
    SpanningFormula,
};
use crate::document_core::table_calc::{
    evaluate_formula_in_table, format_formula_result, formula_after_row_removal, formula_command,
    formula_references, is_invalid_result_error, normalize_formula, split_formula_command,
    stored_formula_references, tokenize, DirectionKind, References, TableContext, Token,
    FORMULA_FIELD_PROP, INVALID_RESULT_TEXT,
};
use crate::error::HwpError;
use crate::model::control::{Control, Field, FieldType, Parameter, ParameterList};
use crate::model::table::Table;
use crate::parser::tags;

/// 표 안의 계산식 필드 하나.
struct TableFormula {
    cell: usize,
    para: usize,
    /// 셀 문단에서 결과가 시작하는 글자 자리와 문단 나누기를 포함한 결과의 범위.
    start: usize,
    span: Option<SpanningFormula>,
    /// 문단 `controls` 번호
    control: usize,
    row: usize,
    col: usize,
    formula: String,
    result_format: String,
    last_result: String,
    /// 지금 셀에 보이는 결과 글
    text: String,
    /// 식이 참조하는 0-based (열, 행). 읽을 수 없는 식이면 `None`.
    refs: Option<References>,
}

/// 표의 셀 값과 계산식 셀. 계산식 평가가 셀을 읽는 창구다.
struct TableCells<'a> {
    table: &'a Table,
    by_position: HashMap<(usize, usize), usize>,
    directions: HashMap<(usize, usize), Vec<DirectionKind>>,
}

impl<'a> TableCells<'a> {
    fn new(table: &'a Table, formulas: &[TableFormula]) -> Self {
        let by_position = table
            .cells
            .iter()
            .enumerate()
            .map(|(i, cell)| ((cell.row as usize, cell.col as usize), i))
            .collect();
        let mut directions: HashMap<(usize, usize), Vec<DirectionKind>> = HashMap::new();
        for formula in formulas {
            for token in tokenize(&formula.formula) {
                if let Token::Direction(dir) = token {
                    directions
                        .entry((formula.row, formula.col))
                        .or_default()
                        .push(dir);
                }
            }
        }
        Self {
            table,
            by_position,
            directions,
        }
    }

    /// 셀 첫 문단의 숫자. 계산식 셀은 첫 계산식의 결과를 읽는다(한/글 12.30: 결과 8과 4.00이
    /// 나란히 든 셀을 8로 셌다). `results`는 다시 계산하는 중인 계산식 필드의 새 글이다.
    fn value(
        &self,
        col: usize,
        row: usize,
        formulas: &[TableFormula],
        results: &[String],
    ) -> Option<f64> {
        let cell = *self.by_position.get(&(row, col))?;
        let para = self.table.cells[cell].paragraphs.first()?;
        let first = formulas
            .iter()
            .zip(results)
            .filter(|(f, _)| f.cell == cell && f.para == 0)
            .map(|(f, text)| (f.start, text))
            .min_by_key(|(start, _)| *start);
        match first {
            Some((_, text)) if text.contains('\n') => parse_cell_number(&text.replace('\n', "")),
            Some((_, text)) => parse_cell_number(text),
            None => parse_cell_number(&para.text),
        }
    }

    fn exists(&self, col: usize, row: usize) -> bool {
        self.by_position.contains_key(&(row, col))
    }

    fn same_direction(&self, col: usize, row: usize, dir: DirectionKind) -> bool {
        self.directions
            .get(&(row, col))
            .is_some_and(|dirs| dirs.contains(&dir))
    }

    fn context(&self, row: usize, col: usize) -> TableContext {
        TableContext {
            row_count: self.table.row_count as usize,
            col_count: self.table.col_count as usize,
            current_row: row,
            current_col: col,
        }
    }
}

/// 표의 계산식 필드를 한/글이 다시 계산하는 차례(행, 열)로 모은다.
fn table_formulas(table: &Table) -> Vec<TableFormula> {
    let mut formulas = Vec::new();
    let starts: HashSet<(usize, usize)> = (table.cells.iter())
        .map(|cell| (cell.col as usize, cell.row as usize))
        .collect();
    let exists = |col: usize, row: usize| starts.contains(&(col, row));
    for (cell_idx, cell) in table.cells.iter().enumerate() {
        let mut add = |para_idx: usize,
                       control: usize,
                       start: usize,
                       span: Option<SpanningFormula>,
                       text: String| {
            let Some(Control::Field(field)) = cell.paragraphs[para_idx].controls.get(control)
            else {
                return;
            };
            let Some((formula, result_format, last_result)) = split_formula_command(&field.command)
            else {
                return;
            };
            let ctx = TableContext {
                row_count: table.row_count as usize,
                col_count: table.col_count as usize,
                current_row: cell.row as usize,
                current_col: cell.col as usize,
            };
            formulas.push(TableFormula {
                refs: stored_formula_references(formula, &ctx, &exists).ok(),
                cell: cell_idx,
                para: para_idx,
                start,
                span,
                control,
                row: cell.row as usize,
                col: cell.col as usize,
                formula: formula.to_string(),
                result_format: result_format.to_string(),
                last_result: last_result.to_string(),
                text,
            });
        };
        for (para_idx, para) in cell.paragraphs.iter().enumerate() {
            for range in &para.field_ranges {
                if !matches!(para.controls.get(range.control_idx),
                    Some(Control::Field(f)) if f.field_type == FieldType::Formula)
                {
                    continue;
                }
                add(
                    para_idx,
                    range.control_idx,
                    range.start_char_idx,
                    None,
                    para.text
                        .chars()
                        .skip(range.start_char_idx)
                        .take(range.end_char_idx.saturating_sub(range.start_char_idx))
                        .collect(),
                );
            }
        }
        for span in spanning_formulas(&cell.paragraphs) {
            add(
                span.first,
                span.control,
                span.start,
                Some(span),
                span.value(&cell.paragraphs),
            );
        }
    }
    formulas.sort_by_key(|f| (f.row, f.col, f.cell, f.para, f.start));
    formulas
}

/// 셀이 참조 (열, 행)에서 시작하는가. 합쳐져 덮인 자리는 읽지 않으므로 덮은 셀을 쓰는 것이 아니다.
fn starts_at(table: &Table, cell: usize, (col, row): (usize, usize)) -> bool {
    (table.cells.get(cell)).is_some_and(|c| (c.col as usize, c.row as usize) == (col, row))
}

/// 셀 자리(병합 범위 포함)가 참조 (열, 행)을 덮는가.
fn covers(table: &Table, cell: usize, (col, row): (usize, usize)) -> bool {
    table.cells.get(cell).is_some_and(|c| {
        let (r, c0) = (c.row as usize, c.col as usize);
        (r..r + c.row_span.max(1) as usize).contains(&row)
            && (c0..c0 + c.col_span.max(1) as usize).contains(&col)
    })
}

/// 서로 참조하는 계산식(순환)에 든 계산식 번호. 자기 셀만 참조하는 식은 따로 본다. 한/글 12.30은
/// 서로 참조하는 식(A1 `=B1+1`, B1 `=A1+1`)의 결과를 그대로 두었다. 없는 셀을 가리켜 오류인 식은 순환을 잇지 않는다
/// (한글 2024: D1 `=D2+1`의 D2가 덮이면 D1은 오류, 덮은 셀의 `=D1+1`은 1). 범위 안의 덮인 자리도 읽지 않으므로 덮은 셀의
/// 식을 참조하지 않는다.
// ponytail: 계산식마다 너비 우선 탐색이라 O(n·(n+e))다. 표 하나의 계산식 수에서는 충분하고, 커지면 SCC로 바꾼다.
fn cyclic_formulas(formulas: &[TableFormula]) -> Vec<bool> {
    let edges: Vec<Vec<usize>> = formulas
        .iter()
        .map(|f| {
            let refs = match &f.refs {
                Some(refs) if !refs.missing => refs.cells.as_slice(),
                _ => &[],
            };
            (0..formulas.len())
                .filter(|&j| {
                    formulas[j].cell != f.cell && refs.contains(&(formulas[j].col, formulas[j].row))
                })
                .collect()
        })
        .collect();
    (0..formulas.len())
        .map(|start| {
            let mut seen = vec![false; formulas.len()];
            let mut queue = edges[start].clone();
            while let Some(next) = queue.pop() {
                if next == start {
                    return true;
                }
                if !std::mem::replace(&mut seen[next], true) {
                    queue.extend(&edges[next]);
                }
            }
            false
        })
        .collect()
}

/// 자기 셀을 참조하는 식인가. 한/글 12.30은 이런 식(A2 `=A2+1`)에 "잘못된 계산식"을 썼다.
fn refers_to_itself(table: &Table, formula: &TableFormula) -> bool {
    (formula.refs.iter())
        .flat_map(|refs| &refs.cells)
        .any(|&r| covers(table, formula.cell, r))
}

/// 자기 셀이나 서로 참조하여 값을 내지 않는 계산식의 (셀, 문단, 컨트롤) 번호.
pub(crate) fn formulas_referring_back(table: &Table) -> HashSet<(usize, usize, usize)> {
    let formulas = table_formulas(table);
    let cyclic = cyclic_formulas(&formulas);
    (formulas.iter().zip(cyclic))
        .filter(|(formula, cyclic)| *cyclic || refers_to_itself(table, formula))
        .map(|(formula, _)| (formula.cell, formula.para, formula.control))
        .collect()
}

/// 계산 결과를 셀 글로. 값을 낼 수 없는 식은 한/글처럼 "잘못된 계산식"을 쓰고, 읽을 수 없는 식은
/// `Err`로 돌려준다.
fn result_text(
    evaluated: Result<(f64, Vec<(usize, usize)>), String>,
    result_format: &str,
) -> Result<(Option<f64>, String), String> {
    match evaluated {
        Ok((value, _)) => Ok((Some(value), format_formula_result(value, result_format))),
        Err(error) if is_invalid_result_error(&error) => {
            Ok((None, INVALID_RESULT_TEXT.to_string()))
        }
        Err(error) => Err(error),
    }
}

/// 한/글 저장본처럼 FORMULA 필드의 명령과 HWPX 매개변수(Prop·Command·Formula·ResultFormat·
/// LastResult)를 함께 쓴다.
pub(super) fn set_formula_command(
    field: &mut Field,
    formula: &str,
    result_format: &str,
    last_result: &str,
) {
    field.command = formula_command(formula, result_format, last_result);
    let string = |name: &str, value: &str| Parameter::String {
        name: Some(name.to_string()),
        value: value.to_string(),
        preserve_space: false,
    };
    field.parameters = ParameterList {
        name: None,
        items: vec![
            Parameter::Integer {
                name: Some("Prop".to_string()),
                value: FORMULA_FIELD_PROP as i64,
            },
            string("Command", &field.command),
            string("Formula", formula),
            string("ResultFormat", result_format),
            string("LastResult", last_result),
        ],
    };
    field.raw_parameters_xml = None;
}

/// 셀이 시작하지 않는 행을 지운 표의 계산식이 지우기 전과 같은 셀을 가리키게 한다. `above`는 경계 번호마다 그 위에
/// 남은 행의 수, `rows`는 셀마다 지우기 전의 행, `referring_back`은 지우기 전에 구한 `formulas_referring_back`이다.
/// 결과 글은 그대로 둔다.
pub(crate) fn follow_removed_rows(
    table: &mut Table,
    rows: &[u16],
    above: &[u16],
    referring_back: &HashSet<(usize, usize, usize)>,
) {
    let col_count = usize::from(table.col_count);
    for (index, (cell, &row)) in table.cells.iter_mut().zip(rows).enumerate() {
        let ctx = TableContext {
            row_count: above.len() - 1,
            col_count,
            current_row: usize::from(row),
            current_col: usize::from(cell.col),
        };
        let controls = (cell.paragraphs.iter_mut().enumerate()).flat_map(|(para, paragraph)| {
            let controls = paragraph.controls.iter_mut().enumerate();
            controls.map(move |(control, field)| ((index, para, control), field))
        });
        for (at, control) in controls {
            let Control::Field(field) = control else {
                continue;
            };
            if field.field_type != FieldType::Formula {
                continue;
            }
            let Some((formula, format, last)) = split_formula_command(&field.command) else {
                continue;
            };
            let refers_back = referring_back.contains(&at);
            if let Some(moved) = formula_after_row_removal(formula, &ctx, above, refers_back) {
                let (format, last) = (format.to_string(), last.to_string());
                set_formula_command(field, &moved, &format, &last);
            }
        }
    }
}

/// 한/글 계산식 창의 결과 형식인가(`%g`, `%.Nf`, 끝의 `,`).
fn valid_result_format(result_format: &str) -> bool {
    let spec = result_format.strip_suffix(',').unwrap_or(result_format);
    spec == "%g"
        || spec
            .strip_prefix("%.")
            .and_then(|rest| rest.strip_suffix('f'))
            .and_then(|n| n.parse::<usize>().ok())
            .is_some_and(|n| n <= 20)
}

/// 표 경로의 마지막 마디를 그 표의 (셀, 셀 문단)으로 바꾼 셀 문단 경로.
fn formula_cell_path(
    path: &[(usize, usize, usize)],
    cell: usize,
    para: usize,
) -> Vec<(usize, usize, usize)> {
    let mut full = path.to_vec();
    if let Some(last) = full.last_mut() {
        last.1 = cell;
        last.2 = para;
    }
    full
}

impl DocumentCore {
    /// 셀 경로의 마지막 마디가 가리키는 표. 본문 표는 마디 하나(`[(표, _, _)]`)다.
    fn formula_table(
        &self,
        section_idx: usize,
        parent_para_idx: usize,
        path: &[(usize, usize, usize)],
    ) -> Result<&Table, HwpError> {
        if path.len() > 1 {
            return self.resolve_table_by_path(section_idx, parent_para_idx, path);
        }
        match self
            .document
            .sections
            .get(section_idx)
            .and_then(|s| s.paragraphs.get(parent_para_idx))
            .and_then(|p| {
                p.controls
                    .get(path.first().map_or(usize::MAX, |entry| entry.0))
            }) {
            Some(Control::Table(table)) => Ok(table),
            _ => Err(HwpError::RenderError("표 컨트롤이 아님".into())),
        }
    }

    fn formula_cell_para_mut(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        path: &[(usize, usize, usize)],
        cell: usize,
        para: usize,
    ) -> Result<&mut crate::model::paragraph::Paragraph, HwpError> {
        if path.len() == 1 {
            return self.get_cell_paragraph_mut(
                section_idx,
                parent_para_idx,
                path[0].0,
                cell,
                para,
            );
        }
        self.get_cell_paragraph_mut_by_path(
            section_idx,
            parent_para_idx,
            &formula_cell_path(path, cell, para),
        )
    }

    /// 첫 문단의 시작 부호와 마지막 문단의 끝 표지가 한 문단에 모이면 다시 한 필드 범위가 된다.
    fn join_formula_result(
        &mut self,
        section: usize,
        parent: usize,
        path: &[(usize, usize, usize)],
        cell: usize,
        span: SpanningFormula,
    ) -> Result<(), HwpError> {
        for para in (span.first + 1..=span.last).rev() {
            self.merge_paragraph_in_cell_by_path(
                section,
                parent,
                &formula_cell_path(path, cell, para),
            )?;
        }
        Ok(())
    }

    /// 셀 글 교체. `field_control`을 주면 넣는 글을 그 필드가 품는다. 본문 표는 셀 글 교체
    /// 경로를 그대로 쓰고, 중첩 표·머리말 표는 셀 경로 편집처럼 그 셀 문단을 다시 짠다.
    /// 쪽 나눔은 미룬다.
    #[allow(clippy::too_many_arguments)]
    fn replace_formula_cell_text(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        path: &[(usize, usize, usize)],
        cell: usize,
        para: usize,
        start: usize,
        delete_count: usize,
        text: &str,
        field_control: Option<usize>,
    ) -> Result<String, HwpError> {
        if path.len() == 1 {
            return self.replace_text_in_cell_field_impl(
                section_idx,
                parent_para_idx,
                path[0].0,
                cell,
                para,
                start,
                delete_count,
                text,
                false,
                field_control,
                false,
            );
        }
        let full = formula_cell_path(path, cell, para);
        if field_control.is_none() && delete_count == 0 {
            // 계산식 지우기가 결과를 일반 글로 다시 넣는다 — 셀 경로 글 넣기와 같다.
            return self.insert_text_in_cell_by_path(
                section_idx,
                parent_para_idx,
                &full,
                start,
                text,
            );
        }
        let cell_para = self.get_cell_paragraph_mut_by_path(section_idx, parent_para_idx, &full)?;
        cell_para.replace_text_keeping_slots(start, delete_count, text, field_control, false);
        self.reflow_cell_paragraph_by_path(section_idx, parent_para_idx, &full, para);
        self.recalculate_cell_paragraph_vpos_by_path(
            section_idx,
            parent_para_idx,
            &full,
            para,
            None,
        );
        self.mark_cell_control_dirty(section_idx, parent_para_idx, full[0].0);
        if let Some(section) = self.document.sections.get_mut(section_idx) {
            section.raw_stream = None;
        }
        self.mark_section_dirty(section_idx);
        Ok(r#"{"ok":true,"cellFlowChanged":true}"#.to_string())
    }

    /// 계산식을 표의 셀 값과 계산식 셀로 평가한다(`evaluate_table_formula`와 같은 규칙).
    pub(super) fn evaluate_formula_at(
        &self,
        section_idx: usize,
        parent_para_idx: usize,
        path: &[(usize, usize, usize)],
        row: usize,
        col: usize,
        formula: &str,
    ) -> Result<(f64, Vec<(usize, usize)>), String> {
        let table = self
            .formula_table(section_idx, parent_para_idx, path)
            .map_err(|e| e.to_string())?;
        let formulas = table_formulas(table);
        let cells = TableCells::new(table, &formulas);
        let results: Vec<String> = formulas.iter().map(|f| f.text.clone()).collect();
        evaluate_formula_in_table(
            formula,
            &cells.context(row, col),
            &|c, r| cells.value(c, r, &formulas, &results),
            &|c, r, dir| cells.same_direction(c, r, dir),
            &|c, r| cells.exists(c, r),
        )
    }

    /// 계산식 편집이 미룬 쪽 나눔을 끝낸다. 묶음 안에서는 묶음 끝이 한 번 나눈다.
    fn paginate_formula_edit(&mut self) {
        if !self.batch_mode {
            self.flush_deferred_pagination();
        }
    }

    /// 셀에 계산식 필드를 넣거나 그 셀 계산식을 바꾼다(한/글 표 > 계산식·쉬운 계산식·블록 계산식).
    ///
    /// 셀 첫 문단의 글은 계산 결과로 바뀐다. 결과 형식은 `%g`(기본)·`%.Nf`(소수 N자리)에 세 자리
    /// 쉼표면 `,`를 붙인다. 0으로 나누기처럼 값을 낼 수 없으면 "잘못된 계산식"을 쓴다. 자기 셀을
    /// 참조하거나 다른 계산식과 서로 참조하는 식은 받지 않는다. 넣은 뒤 표의 계산식을 다시 계산한다.
    pub fn set_table_cell_formula(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        control_idx: usize,
        cell_idx: usize,
        formula: &str,
        result_format: &str,
    ) -> Result<String, HwpError> {
        self.set_table_cell_formula_by_path(
            section_idx,
            parent_para_idx,
            &[(control_idx, cell_idx, 0)],
            None,
            formula,
            result_format,
        )
    }

    /// [`DocumentCore::set_table_cell_formula`]의 셀 경로 변형. 경로의 마지막 마디가 결과 셀
    /// (`(표, 셀, _)`)이고, 중첩 표와 머리말·꼬리말 표(첫 마디가 머리말·꼬리말)도 받는다.
    ///
    /// `caret`은 결과 셀 안 캐럿 `(셀 문단, 글자, 개체 뒤)`다. 캐럿을 주면 한/글 12.30 쉬운
    /// 계산식처럼 셀의 글·개체·필드를 그대로 두고 캐럿 자리에 친 글처럼 식을 넣는다(한/글: 그림 앞
    /// 캐럿은 `24`+그림, 하이퍼링크 끝은 링크 밖 `링크24`, 그림+글 셀은 `24`+그림+`뒤 글`, 떠 있는
    /// 그림만 든 셀은 그림 뒤 `24`). 입력 중이 아닌 빈 누름틀은 결과 뒤에 남는다(한/글 블록 합계:
    /// `9`+누름틀, 누름틀 안 캐럿이면 그 안). 캐럿이 계산 결과에 있으면 그 식을 바꾼다.
    /// 캐럿이 없으면 계산식이 든 첫 문단(없으면 첫 문단)에서 그 식을 바꾸거나, 그 문단 글을 결과로
    /// 바꾼다.
    pub fn set_table_cell_formula_by_path(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        path: &[(usize, usize, usize)],
        caret: Option<(usize, usize, bool)>,
        formula: &str,
        result_format: &str,
    ) -> Result<String, HwpError> {
        self.set_cell_formula_with_affinity(
            section_idx,
            parent_para_idx,
            path,
            caret,
            formula,
            result_format,
            true,
            None,
        )
    }

    /// 화면 캐럿은 활성 필드로 경계 양쪽을 구분한다. 글자 자리만 받는 호출은 종전의 기준을 따른다.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn set_cell_formula_with_affinity(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        path: &[(usize, usize, usize)],
        caret: Option<(usize, usize, bool)>,
        formula: &str,
        result_format: &str,
        infer_bookmark: bool,
        between: Option<usize>,
    ) -> Result<String, HwpError> {
        let formula = &normalize_formula(formula);
        if !valid_result_format(result_format) {
            return Err(HwpError::RenderError(format!(
                "계산식 결과 형식 오류: {result_format}"
            )));
        }
        let cell_idx = path
            .last()
            .ok_or_else(|| HwpError::RenderError("경로가 비어있습니다".into()))?
            .1;
        let table = self.formula_table(section_idx, parent_para_idx, path)?;
        let cell = table
            .cells
            .get(cell_idx)
            .ok_or_else(|| HwpError::RenderError(format!("셀 인덱스 {cell_idx} 범위 초과")))?;
        let (row, col) = (cell.row as usize, cell.col as usize);
        let has_formula = |p: &crate::model::paragraph::Paragraph| {
            p.field_ranges.iter().any(|range| {
                matches!(
                    p.controls.get(range.control_idx),
                    Some(Control::Field(f)) if f.field_type == FieldType::Formula
                )
            })
        };
        // 한컴은 결과 위에서 다시 실행한 식만 고치고, 같은 문단의 다른 자리에는 새 식을 넣는다.
        let selected = |first: usize, start: usize, last: usize, end: usize| {
            caret.is_none_or(|(p, offset, after)| {
                let pos = (p, offset);
                if !((first, start)..=(last, end)).contains(&pos) {
                    return false;
                }
                // 결과와 맞닿은 인라인 개체 너머나 두 개체 사이에서 실행하면 새 식을 넣는다.
                if pos == (first, start)
                    && (first, start) != (last, end)
                    && !after
                    && cell.paragraphs.get(p).is_some_and(|para| {
                        para.controls
                            .iter()
                            .zip(para.control_edit_positions())
                            .any(|(c, at)| at == offset && c.is_logical_inline())
                    })
                {
                    return false;
                }
                between.is_none() && (pos != (last, end) || !after)
            })
        };
        let span = spanning_formulas(&cell.paragraphs)
            .into_iter()
            .find(|span| selected(span.first, span.start, span.last, span.end));
        let para_idx = span.map_or_else(
            || {
                caret.map_or_else(
                    || cell.paragraphs.iter().position(has_formula).unwrap_or(0),
                    |(para, _, _)| para,
                )
            },
            |span| span.first,
        );
        let para = cell
            .paragraphs
            .get(para_idx)
            .ok_or_else(|| HwpError::RenderError("결과 셀 문단을 찾을 수 없음".into()))?;
        let existing = para.field_ranges.iter().position(|range| {
            selected(para_idx, range.start_char_idx, para_idx, range.end_char_idx)
                && matches!(
                    para.controls.get(range.control_idx),
                    Some(Control::Field(f)) if f.field_type == FieldType::Formula
                )
        });
        let text_len = para.text.chars().count();
        let has_fields = !para.field_ranges.is_empty();
        // 한컴은 떠 있는 개체(글자처럼 취급 아님)만 놓인 자리에서 결과를 그 개체 뒤에 넣는다.
        let positions = para.control_edit_positions();
        let floating_only = |at: usize| {
            let mut spot = para
                .controls
                .iter()
                .zip(&positions)
                .filter(|&(_, &pos)| pos == at)
                .peekable();
            spot.peek().is_some()
                && spot.all(|(c, _)| {
                    matches!(
                        c,
                        Control::Shape(_)
                            | Control::Picture(_)
                            | Control::Table(_)
                            | Control::Equation(_)
                    ) && !c.is_treat_as_char_object()
                })
        };
        // 새 식을 넣을 캐럿 자리. 캐럿이 없으면(None) 문단 글을 결과로 바꾼다.
        let insert_at = caret.map(|(_, offset, after)| {
            (
                offset.min(text_len),
                after || floating_only(offset.min(text_len)),
            )
        });
        // 새 필드는 원시 슬롯 자리를 읽어 넣는다. 읽을 수 없는 문단은 고치기 전에 거절한다.
        if existing.is_none() && span.is_none() {
            raw_slot_gaps(para).map_err(|_| {
                HwpError::RenderError(
                    "계산식 오류: 결과 셀 문단의 글자 자리를 읽을 수 없습니다".into(),
                )
            })?;
        }

        let ctx = TableContext {
            row_count: table.row_count as usize,
            col_count: table.col_count as usize,
            current_row: row,
            current_col: col,
        };
        let refs = formula_references(formula, &ctx)
            .map_err(|e| HwpError::RenderError(format!("계산식 오류: {e}")))?;
        if refs.iter().any(|&r| covers(table, cell_idx, r)) {
            return Err(HwpError::RenderError(
                "계산식 오류: 결과 셀을 참조하는 계산식입니다".into(),
            ));
        }
        // 새 식을 이 셀의 식으로 두고 서로 참조하는 계산식이 생기는지 본다.
        let mut graph: Vec<TableFormula> = table_formulas(table)
            .into_iter()
            .filter(|f| f.cell != cell_idx)
            .collect();
        graph.push(TableFormula {
            cell: cell_idx,
            para: 0,
            start: 0,
            span: None,
            control: 0,
            row,
            col,
            formula: formula.to_string(),
            result_format: String::new(),
            last_result: String::new(),
            text: String::new(),
            refs: Some(References {
                cells: refs.clone(),
                missing: false,
            }),
        });
        if cyclic_formulas(&graph).last() == Some(&true) {
            return Err(HwpError::RenderError(
                "계산식 오류: 서로 참조하는 계산식입니다".into(),
            ));
        }

        let (value, text) = result_text(
            self.evaluate_formula_at(section_idx, parent_para_idx, path, row, col, formula),
            result_format,
        )
        .map_err(|e| HwpError::RenderError(format!("계산식 오류: {e}")))?;

        // 입력값과 순환 참조를 먼저 검사한다. 식이 올바를 때만 나뉜 결과를 합친다.
        let existing = if let Some(span) = span {
            self.join_formula_result(section_idx, parent_para_idx, path, cell_idx, span)?;
            let para =
                self.formula_cell_para_mut(section_idx, parent_para_idx, path, cell_idx, para_idx)?;
            Some(
                para.field_ranges
                    .iter()
                    .position(|r| r.control_idx == span.control)
                    .ok_or_else(|| {
                        HwpError::RenderError("계산식 범위를 찾을 수 없습니다".into())
                    })?,
            )
        } else {
            existing
        };
        let (control, start, old_len) = match existing {
            Some(range_idx) => {
                let para = self.formula_cell_para_mut(
                    section_idx,
                    parent_para_idx,
                    path,
                    cell_idx,
                    para_idx,
                )?;
                let range = para.field_ranges[range_idx].clone();
                (
                    range.control_idx,
                    range.start_char_idx,
                    range.end_char_idx - range.start_char_idx,
                )
            }
            None => {
                // 풀 필드가 입력 중인 누름틀일 수 있다.
                if insert_at.is_none() && has_fields {
                    self.clear_active_field();
                }
                let field_id = self.next_click_here_field_id();
                let active = super::text_editing::active_field_control(
                    self.active_field.as_ref(),
                    section_idx,
                    parent_para_idx,
                    Some(&formula_cell_path(path, cell_idx, para_idx)),
                );
                let para = self.formula_cell_para_mut(
                    section_idx,
                    parent_para_idx,
                    path,
                    cell_idx,
                    para_idx,
                )?;
                let at = match insert_at {
                    Some((at, after)) => {
                        // 캐럿에 친 글처럼 자리 글자를 넣어 개체 앞·입력 중인 누름틀 안·하이퍼링크 밖을
                        // 고르고, 그 글자 바로 앞에 필드를 넣는다. 자리 글자는 결과를 채운 뒤 지워
                        // 그동안 누름틀이 비지 않게 한다(빈 필드 둘은 안팎을 가릴 수 없다).
                        if let Some(offset) = between {
                            if !super::text_editing::insert_between_objects(
                                para, at, offset, "0", active,
                            ) {
                                return Err(HwpError::RenderError(
                                    "계산식을 넣을 두 개체 사이의 자리를 찾을 수 없습니다".into(),
                                ));
                            }
                        } else if !para.has_clickhere_field_range() && active.is_none() {
                            para.insert_text_at_caret(at, "0", after);
                        } else {
                            // 한컴은 입력 중이 아닌 빈 누름틀을 결과 뒤에 둔다(블록 계산, 누름틀 밖 캐럿).
                            let empty = para
                                .field_ranges
                                .iter()
                                .find(|r| {
                                    r.start_char_idx == at
                                        && r.end_char_idx == at
                                        && Some(r.control_idx) != active
                                        && matches!(
                                            para.controls.get(r.control_idx),
                                            Some(Control::Field(f)) if f.field_type == FieldType::ClickHere
                                        )
                                })
                                .map(|r| r.control_idx);
                            let active = active.or_else(|| {
                                if infer_bookmark && !after && empty.is_none() {
                                    para.bookmark_edges(at).1
                                } else {
                                    None
                                }
                            });
                            para.replace_text_at_control_boundary(
                                at, 0, "0", active, after, empty, false,
                            );
                        }
                        at
                    }
                    None => {
                        // 캐럿 없는 넣기(계산식 창·AI 도구)는 예전처럼 문단의 다른 필드(누름틀·하이퍼링크
                        // 등)를 풀어 그 글째 지우고 문단 글을 결과로 바꾼다. 개체는 둔다.
                        while let Some(control) = para.field_ranges.first().map(|r| r.control_idx) {
                            remove_field_control_in_para(para, control)?;
                        }
                        // 쪽 번호 같은 자동 번호의 자리표시자는 번호째 남기고 그 밖의 글자만 뒤에서부터
                        // 지운다(자리표시자를 지우면 번호 컨트롤의 원시 슬롯이 어긋난다).
                        let owned = para.control_owned_chars();
                        let mut end = para.text.chars().count();
                        while end > 0 {
                            let start = (0..end)
                                .rev()
                                .find(|i| owned.contains(i))
                                .map_or(0, |i| i + 1);
                            if start < end {
                                para.replace_text_keeping_slots(
                                    start,
                                    end - start,
                                    "",
                                    None,
                                    false,
                                );
                            }
                            end = start.saturating_sub(1);
                        }
                        0
                    }
                };
                let field = Field {
                    field_type: FieldType::Formula,
                    extra_properties: FORMULA_FIELD_PROP,
                    field_id,
                    ctrl_id: tags::FIELD_FORMULA,
                    // 한/글은 FORMULA 필드의 fieldid를 ctrl id('%fmu')로 쓴다.
                    instance_id: Some(tags::FIELD_FORMULA),
                    ..Default::default()
                };
                let (start, control) = insert_field_in_para(para, at, field)?;
                if let Some(range) = para
                    .field_ranges
                    .iter_mut()
                    .find(|range| range.control_idx == control)
                {
                    range.end_field_id = tags::FIELD_FORMULA;
                }
                (control, start, 0)
            }
        };
        {
            let para =
                self.formula_cell_para_mut(section_idx, parent_para_idx, path, cell_idx, para_idx)?;
            if let Some(Control::Field(field)) = para.controls.get_mut(control) {
                set_formula_command(field, formula, result_format, &text);
            }
        }
        if let Some(section) = self.document.sections.get_mut(section_idx) {
            section.raw_stream = None;
        }
        self.replace_formula_cell_text(
            section_idx,
            parent_para_idx,
            path,
            cell_idx,
            para_idx,
            start,
            old_len,
            &text,
            Some(control),
        )?;
        if existing.is_none() && insert_at.is_some() {
            self.replace_formula_cell_text(
                section_idx,
                parent_para_idx,
                path,
                cell_idx,
                para_idx,
                start + text.chars().count(),
                1,
                "",
                None,
            )?;
            // 자리 글자를 지우면 캐럿에서 끝나던 바깥 필드(책갈피 등)와 계산식의 끝이 한 자리에 모인다.
            // 같은 자리의 필드 끝은 field_ranges 차례로 쓰이므로 안쪽 계산식을 바깥 필드보다 앞에 둬
            // 필드가 엇갈리지 않게 한다.
            let para =
                self.formula_cell_para_mut(section_idx, parent_para_idx, path, cell_idx, para_idx)?;
            if let Some(mine) = para
                .field_ranges
                .iter()
                .position(|r| r.control_idx == control)
            {
                let (from, to) = (
                    para.field_ranges[mine].start_char_idx,
                    para.field_ranges[mine].end_char_idx,
                );
                if let Some(outer) = para.field_ranges[..mine]
                    .iter()
                    .position(|r| r.end_char_idx == to && r.start_char_idx <= from)
                {
                    let range = para.field_ranges.remove(mine);
                    para.field_ranges.insert(outer, range);
                }
            }
        }
        // 이 셀을 쓰는 계산식은 손으로 고친 결과까지 다시 계산한다. 쪽은 끝에 한 번 나눈다.
        self.recalculate_table_formulas_by_path(
            section_idx,
            parent_para_idx,
            path,
            Some(cell_idx),
            false,
        )?;
        self.paginate_formula_edit();

        let cells: Vec<_> = refs
            .into_iter()
            .map(|(col, row)| serde_json::json!({"row": row, "col": col}))
            .collect();
        Ok(serde_json::json!({
            "ok": true,
            "result": value,
            "text": text,
            "paraIdx":para_idx,
            "start":start,
            "formula": formula,
            "cells": cells,
        })
        .to_string())
    }

    /// 셀의 계산식 필드를 지우고 결과 글은 일반 글로 남긴다(한/글 12.30 계산식 지우기: 결과 6이
    /// 글로 남았다). 결과: `{"ok":true,"removed":지운 수}`.
    pub fn remove_table_cell_formulas(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        control_idx: usize,
        cell_idx: usize,
    ) -> Result<String, HwpError> {
        self.remove_table_cell_formulas_by_path(
            section_idx,
            parent_para_idx,
            &[(control_idx, cell_idx, 0)],
        )
    }

    /// [`DocumentCore::remove_table_cell_formulas`]의 셀 경로 변형. 경로의 마지막 마디가 그 셀이다.
    pub fn remove_table_cell_formulas_by_path(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        path: &[(usize, usize, usize)],
    ) -> Result<String, HwpError> {
        self.remove_cell_formulas(section_idx, parent_para_idx, path, None)
    }

    /// 결과 글의 상황별 메뉴는 누른 계산식만, 셀 단위 명령은 그 셀의 모든 식을 푼다.
    pub(crate) fn remove_cell_formulas(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        path: &[(usize, usize, usize)],
        control: Option<usize>,
    ) -> Result<String, HwpError> {
        let &(_, cell_idx, first_para) = path
            .last()
            .ok_or_else(|| HwpError::RenderError("경로가 비어있습니다".into()))?;
        let paragraphs = &self
            .formula_table(section_idx, parent_para_idx, path)?
            .cells
            .get(cell_idx)
            .ok_or_else(|| HwpError::RenderError(format!("셀 인덱스 {cell_idx} 범위 초과")))?
            .paragraphs;
        let para_count = paragraphs.len();
        let target = control.map(|index| (first_para, index));
        let mut removed = 0;
        // 계산식 지우기는 결과의 문단 나눔도 일반 글처럼 그대로 둔다.
        for span in spanning_formulas(paragraphs).into_iter().rev() {
            if target.is_some_and(|at| at != (span.first, span.control)) {
                continue;
            }
            let paras = self.get_cell_paragraphs_mut_by_path(section_idx, parent_para_idx, path)?;
            if !paras[span.first].remove_unclosed_field_begin(span.control) {
                return Err(HwpError::RenderError(
                    "계산식의 시작을 찾을 수 없습니다".into(),
                ));
            }
            paras[span.last].remove_orphan_field_end(span.marker);
            paras[span.last].invalidate_layout_inputs();
            self.document.sections[section_idx].raw_stream = None;
            self.mark_cell_control_dirty(section_idx, parent_para_idx, path[0].0);
            self.mark_section_dirty(section_idx);
            removed += 1;
        }
        for para_idx in 0..para_count {
            if target.is_some_and(|(p, _)| para_idx != p) {
                continue;
            }
            while target.is_none() || removed == 0 {
                let para = self.formula_cell_para_mut(
                    section_idx,
                    parent_para_idx,
                    path,
                    cell_idx,
                    para_idx,
                )?;
                let Some(control_idx) = para
                    .field_ranges
                    .iter()
                    .find(|range| {
                        target.is_none_or(|(_, index)| index == range.control_idx)
                            && matches!(
                                para.controls.get(range.control_idx),
                                Some(Control::Field(f)) if f.field_type == FieldType::Formula
                            )
                    })
                    .map(|range| range.control_idx)
                else {
                    break;
                };
                // 결과를 지우고 같은 글자 위치에 다시 넣으면 앞뒤 수식·그림의 순서가 바뀐다.
                // 필드 부호만 벗겨 결과의 글자 모양과 개체 사이 위치를 함께 남긴다.
                if !para.unwrap_field_control(control_idx) {
                    return Err(HwpError::RenderError(
                        "계산식의 경계를 찾을 수 없습니다".into(),
                    ));
                }
                let full = formula_cell_path(path, cell_idx, para_idx);
                self.reflow_cell_paragraph_by_path(section_idx, parent_para_idx, &full, para_idx);
                self.recalculate_cell_paragraph_vpos_by_path(
                    section_idx,
                    parent_para_idx,
                    &full,
                    para_idx,
                    None,
                );
                self.document.sections[section_idx].raw_stream = None;
                self.mark_cell_control_dirty(section_idx, parent_para_idx, full[0].0);
                self.mark_section_dirty(section_idx);
                removed += 1;
            }
        }
        if removed > 0 {
            self.paginate_formula_edit();
        } else if target.is_some() {
            return Err(HwpError::RenderError(
                "지울 계산식을 찾을 수 없습니다".into(),
            ));
        }
        Ok(serde_json::json!({"ok": true, "removed": removed}).to_string())
    }

    /// 행을 지운 표의 계산식을 바로 다시 계산한다(한글 2024). 셀 합치기는 다음에 셀을 고칠 때까지 옛 값을 두므로 부르지
    /// 않는다. 고친 셀이 남아 있지 않으므로 없는 번호를 넘겨 손으로 고친 결과는 지킨다.
    pub(super) fn recalculate_formulas_after_row_delete(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        path: &[(usize, usize, usize)],
    ) -> Result<(), HwpError> {
        const DELETED_CELL: Option<usize> = Some(usize::MAX);
        self.recalculate_table_formulas_by_path(
            section_idx,
            parent_para_idx,
            path,
            DELETED_CELL,
            true,
        )
        .map(|_| ())
    }

    /// 표의 계산식 필드를 다시 계산한다. 한/글처럼 표의 셀을 고칠 때마다 부른다.
    ///
    /// `edited_cell`은 고친 셀이다. 손으로 고친 결과(셀 글이 마지막 결과와 다름)는 그 식이 이
    /// 셀을 쓸 때만 다시 계산하고, `None`이면 모두 다시 계산한다. 읽을 수 없는 식과 서로 참조하는
    /// 식은 마지막 결과를 둔다. 셀 쪽 나눔은 미루며 `paginate`면 끝에 쪽을 나눈다. 결과:
    /// `{"ok":true,"changed":[셀 번호…],"cellFlowChanged":bool}`.
    pub fn recalculate_table_formulas(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        control_idx: usize,
        edited_cell: Option<usize>,
        paginate: bool,
    ) -> Result<String, HwpError> {
        self.recalculate_table_formulas_by_path(
            section_idx,
            parent_para_idx,
            &[(control_idx, 0, 0)],
            edited_cell,
            paginate,
        )
    }

    /// [`DocumentCore::recalculate_table_formulas`]의 셀 경로 변형. 경로의 마지막 마디의 표를
    /// 다시 계산한다(그 마디의 셀·셀 문단 번호는 쓰지 않는다).
    pub fn recalculate_table_formulas_by_path(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        path: &[(usize, usize, usize)],
        edited_cell: Option<usize>,
        paginate: bool,
    ) -> Result<String, HwpError> {
        let table = self.formula_table(section_idx, parent_para_idx, path)?;
        let formulas = table_formulas(table);
        if formulas.is_empty() {
            return Ok(r#"{"ok":true,"changed":[],"cellFlowChanged":false}"#.to_string());
        }
        let cyclic = cyclic_formulas(&formulas);
        let cells = TableCells::new(table, &formulas);
        // 값을 낼 수 없어 "잘못된 계산식"을 쓸 식.
        let invalid: Vec<bool> = formulas
            .iter()
            .map(|f| f.refs.as_ref().is_some_and(|refs| refs.missing) || refers_to_itself(table, f))
            .collect();
        let active: Vec<bool> = formulas
            .iter()
            .zip(&cyclic)
            .zip(&invalid)
            .map(|((f, &cycle), &invalid)| {
                let Some(refs) = &f.refs else {
                    return false;
                };
                // 자기 셀을 참조하는 식의 결과를 손으로 고친 것은 그 식이 쓰는 셀을 고친 것이 아니다.
                (invalid || !cycle)
                    && (f.text == f.last_result
                        || edited_cell.is_none_or(|edited| {
                            edited != f.cell
                                && refs.cells.iter().any(|&r| starts_at(table, edited, r))
                        }))
            })
            .collect();
        // 오류로 정해진 식은 먼저 적어, 그 셀을 읽는 앞쪽 식도 새 글로 계산한다.
        let mut results: Vec<String> = (formulas.iter().zip(&invalid).zip(&active))
            .map(|((f, &invalid), &active)| {
                if invalid && active {
                    INVALID_RESULT_TEXT.to_string()
                } else {
                    f.text.clone()
                }
            })
            .collect();
        // 앞 셀이 뒤 셀의 계산식을 참조해도 바뀐 값을 쓰도록 바뀌지 않을 때까지 되풀이한다. 순환은
        // 위에서 뺐으므로 참조 깊이만큼 돈다.
        for _ in 0..=formulas.len() {
            let mut changed = false;
            for (i, formula) in formulas.iter().enumerate() {
                if !active[i] || invalid[i] {
                    continue;
                }
                let evaluated = evaluate_formula_in_table(
                    &formula.formula,
                    &cells.context(formula.row, formula.col),
                    &|c, r| cells.value(c, r, &formulas, &results),
                    &|c, r, dir| cells.same_direction(c, r, dir),
                    &|c, r| cells.exists(c, r),
                );
                let Ok((_, text)) = result_text(evaluated, &formula.result_format) else {
                    continue;
                };
                if results[i] != text {
                    results[i] = text;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }

        let mut changed_cells = Vec::new();
        let mut flow_changed = false;
        // 같은 셀에 다른 계산식도 있으면 뒤 문단부터 합쳐 앞 문단의 주소를 지킨다.
        for ((formula, text), _) in formulas
            .iter()
            .zip(&results)
            .zip(&active)
            .filter(|(_, &active)| active)
            .rev()
        {
            if *text == formula.text && *text == formula.last_result {
                continue;
            }
            if let Some(span) = formula.span {
                if *text == formula.text {
                    continue;
                }
                self.join_formula_result(section_idx, parent_para_idx, path, formula.cell, span)?;
                flow_changed = true;
            }
            let para = self.formula_cell_para_mut(
                section_idx,
                parent_para_idx,
                path,
                formula.cell,
                formula.para,
            )?;
            let range = para
                .field_ranges
                .iter()
                .find(|range| range.control_idx == formula.control)
                .cloned()
                .ok_or_else(|| HwpError::RenderError("계산식 범위를 찾을 수 없습니다".into()))?;
            if let Some(Control::Field(field)) = para.controls.get_mut(formula.control) {
                set_formula_command(field, &formula.formula, &formula.result_format, text);
            }
            if let Some(section) = self.document.sections.get_mut(section_idx) {
                section.raw_stream = None;
            }
            if *text == formula.text {
                continue;
            }
            let edited = self.replace_formula_cell_text(
                section_idx,
                parent_para_idx,
                path,
                formula.cell,
                formula.para,
                range.start_char_idx,
                range.end_char_idx - range.start_char_idx,
                text,
                Some(formula.control),
            )?;
            flow_changed |= serde_json::from_str::<serde_json::Value>(&edited)
                .ok()
                .and_then(|v| v.get("cellFlowChanged").and_then(|f| f.as_bool()))
                .unwrap_or(true);
            if !changed_cells.contains(&formula.cell) {
                changed_cells.push(formula.cell);
            }
        }
        changed_cells.reverse();
        if paginate && !changed_cells.is_empty() {
            self.paginate_formula_edit();
        }
        Ok(serde_json::json!({
            "ok": true,
            "changed": changed_cells,
            "cellFlowChanged": flow_changed,
        })
        .to_string())
    }
}
