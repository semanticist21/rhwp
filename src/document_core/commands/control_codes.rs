//! 한컴 편집 > 조판 부호 지우기와 찾아가기 > 조판 부호 (한컴 12.30 목록 이름 그대로).
//!
//! 문서를 본문·표 셀·글상자·캡션·머리말·꼬리말·각주·미주까지 문서 차례로 훑어 갈래별 자리를
//! 준다. 지우기는 한컴 12.30 저장본으로 확인한 대로 한다.
//!
//! - 필드(누름틀·날짜·파일 경로·문서 요약·메모·메일 머지·교정 부호·상호 참조·하이퍼링크 …)는
//!   글을 남기고 필드만 푼다. 하이퍼링크는 링크를 걸 때 덮은 색·밑줄도 되돌린다.
//! - 표·그림·각주·머리말 같은 개체는 내용째 지운다. 홀로 있던 문단은 빈 문단으로 남는다.
//! - 탭·강제 줄 나눔·고정폭·묶음 빈 칸은 그 글자를 지운다.
//! - 개요 문단은 바탕글로, 문단 번호는 번호 없는 문단 모양으로 바꾼다. 강제 쪽 나눔은 나눔만 끈다.
//! - 구역 시작은 그 구역을 앞 구역에 합치고, 바탕쪽은 구역의 바탕쪽을 모두 지운다.
//!
//! 문서 전체에서 지울 때는 한컴 12.30처럼 바탕쪽과 숨은 설명 안도 지운다. 그 자리는 캐럿 주소가
//! 없어 찾아가기·블록 지우기가 받는 목록에는 넣지 않는다. 메모 본문 안은 한컴 12.30도 지우지 않는다.

use crate::document_core::hyperlink::HyperlinkTarget;
use crate::document_core::DocumentCore;
use crate::error::HwpError;
use crate::model::bin_data::BinDataType;
use crate::model::control::{AutoNumberType, Control, Field, FieldType};
use crate::model::document::Document;
use crate::model::hyperlink::{
    command_bookmark, command_uri, file_link, hwp_link, proof_link_target, HwpLink,
};
use crate::model::paragraph::{ColumnBreakType, Paragraph};
use crate::model::shape::ShapeObject;
use crate::model::style::HeadType;
use crate::parser::tags;

/// 경로 한 단계 `(컨트롤, 셀, 그 안 문단)`. 셀 경로 API와 같은 꼴이다.
type Step = (usize, usize, usize);

/// 표·도형 캡션의 셀 번호(셀 경로 API와 같다).
const CAPTION_CELL: usize = 65534;

/// 조판 부호 자리 하나를 지우는 방법.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Erase {
    /// 컨트롤을 내용째 지운다.
    Control(usize),
    /// 필드를 풀고 글을 남긴다.
    Field(usize),
    /// 하이퍼링크 필드를 풀고 링크 서식을 되돌린다.
    Hyperlink(usize, u32),
    /// 글자 하나를 지운다.
    Char(usize),
    /// 제목 차례 표시를 지운다.
    TitleMark(usize),
    /// 개요 문단을 바탕글로 바꾼다.
    Outline,
    /// 문단 번호를 뗀다.
    Numbering,
    /// 강제 쪽 나눔을 끈다.
    PageBreak,
    /// 구역을 앞 구역에 합친다.
    Section,
    /// 구역의 바탕쪽을 모두 지운다.
    MasterPages,
    /// 찾아가기에만 쓰는 자리(문단 시작·끝, 하이픈, 단 나누기).
    None,
}

/// 경로 한 단계의 공개 꼴.
#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ControlCodeStep {
    pub control_index: usize,
    pub cell_index: usize,
    pub cell_para_index: usize,
    /// `cell`·`caption`·`textBox`·`footnote`·`endnote`·`header`·`footer`
    pub area: &'static str,
    /// 머리말·꼬리말의 적용 쪽(0 양 쪽·1 짝수 쪽·2 홀수 쪽).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub apply_to: Option<u8>,
}

/// 조판 부호 자리 하나.
#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ControlCode {
    /// 한컴 목록 이름.
    pub kind: &'static str,
    pub section: usize,
    /// 본문 문단. 안쪽 자리는 그 자리를 담은 본문 문단이다.
    pub para: usize,
    /// 본문 문단에서 이 자리를 담은 문단까지의 경로. 본문이면 비었다.
    pub path: Vec<ControlCodeStep>,
    /// 그 문단의 글자 자리.
    pub offset: usize,
    /// 컨트롤 번호(컨트롤·필드 자리).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub control: Option<usize>,
    /// 글자 번호(탭·강제 줄 나눔·빈 칸·하이픈 자리).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub char: Option<usize>,
    /// 지우면 그 문단에서 줄어드는 논리 칸 수(글자, 글자처럼 취급한 개체·주석·덧말·겹침).
    pub width: usize,
    /// 찾아보기(색인 표시)의 첫 번째·두 번째 낱말.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub index_keys: Option<(String, String)>,
    /// 교정 부호의 종류·명령과 끝 자리.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proof: Option<ProofMarkRange>,
    #[serde(skip)]
    erase: Erase,
    /// 바탕쪽 안 자리면 그 바탕쪽 번호. `para`는 그 바탕쪽의 문단이다.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub master: Option<usize>,
}

/// 교정 부호 필드의 종류·명령과, 시작 문단과 같은 문단 목록에서 끝나는 자리.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProofMarkRange {
    /// OWPML `type`에서 `PROOFREADING_MARKS_`를 뗀 이름.
    #[serde(rename = "type")]
    pub mark: String,
    pub command: String,
    /// 범위 부호의 순번. 나눔표 명령의 마지막 번호가 짝 부호의 이 순번이다. 글 자리 부호는 0이다.
    pub order: u32,
    pub end_para: usize,
    pub end: usize,
    pub field_id: u32,
    /// 자료 연결이 여는 곳. 연결하지 않은 설명이면 없다.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub link: Option<ProofLink>,
}

/// 자료 연결의 대상. 하이퍼링크 조회와 같은 값이다.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct ProofLink {
    pub uri: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bookmark: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hwp: Option<HwpLink>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
}

impl ControlCode {
    fn steps(&self) -> Vec<Step> {
        self.path
            .iter()
            .map(|s| (s.control_index, s.cell_index, s.cell_para_index))
            .collect()
    }

    /// `other`와 같은 문단의 자리인가.
    fn shares_paragraph(&self, other: &ControlCode) -> bool {
        (self.section, self.master, self.para) == (other.section, other.master, other.para)
            && self.steps() == other.steps()
    }

    /// `other`가 이 자리의 컨트롤(바탕쪽 지우기면 그 구역의 바탕쪽) 안에 드는가.
    fn contains(&self, other: &ControlCode) -> bool {
        if self.erase == Erase::MasterPages {
            return self.section == other.section && other.master.is_some();
        }
        let Erase::Control(ci) = self.erase else {
            return false;
        };
        let (mine, theirs) = (self.steps(), other.steps());
        self.section == other.section
            && self.master == other.master
            && self.para == other.para
            && theirs.len() > mine.len()
            && theirs[..mine.len()] == mine[..]
            && theirs[mine.len()].0 == ci
    }
}

/// 컨트롤이 속하는 한컴 갈래. 앞의 것이 대표 이름이다.
fn control_kinds(doc: &Document, control: &Control, at: &Place) -> Vec<&'static str> {
    let picture = |pic: &crate::model::image::Picture| {
        if pic.video.is_some() {
            return vec!["동영상"];
        }
        let bin_data_id = pic.image_attr.bin_data_id;
        let linked = bin_data_id > 0
            && doc
                .doc_info
                .bin_data_list
                .get(usize::from(bin_data_id) - 1)
                .is_some_and(|bin| bin.data_type == BinDataType::Link);
        vec![
            "그림",
            if linked {
                "연결된 그림"
            } else {
                "삽입 그림"
            },
        ]
    };
    let kind = match control {
        // 구역의 첫 구역 정의·단 정의는 구역 시작과 함께 간다.
        Control::SectionDef(_) if at.section > 0 && at.para == 0 && at.path.is_empty() => {
            "구역 시작"
        }
        Control::ColumnDef(_) if !(at.para == 0 && at.path.is_empty()) => "새 단 정의",
        Control::Table(_) => "표",
        Control::Picture(p) => return picture(p),
        Control::Shape(shape) => match &**shape {
            ShapeObject::Picture(p) => return picture(p),
            ShapeObject::Chart(_) => "차트",
            ShapeObject::Ole(_) => "OLE 개체",
            ShapeObject::Line(line) if line.connector.is_some() => "개체 연결선",
            ShapeObject::Rectangle(rect) if rect.text_art.is_some() => "글맵시",
            ShapeObject::Group(_) => "그리기",
            other if other.textbox_shape_count() > 0 => "글상자",
            _ => "그리기",
        },
        Control::Header(_) => "머리말",
        Control::Footer(_) => "꼬리말",
        Control::Footnote(_) => "각주",
        Control::Endnote(_) => "미주",
        Control::AutoNumber(n) => match n.number_type {
            AutoNumberType::Page => "쪽 번호",
            AutoNumberType::Footnote => "각주 번호",
            AutoNumberType::Endnote => "미주 번호",
            AutoNumberType::Picture => "그림 번호",
            AutoNumberType::Table => "표 번호",
            AutoNumberType::Equation => "수식 번호",
            AutoNumberType::TotalPage => "전체 쪽수",
        },
        Control::NewNumber(n) => match n.number_type {
            AutoNumberType::Page => "새 쪽 번호",
            AutoNumberType::Footnote => "새 각주 번호",
            AutoNumberType::Endnote => "새 미주 번호",
            AutoNumberType::Picture => "새 그림 번호",
            AutoNumberType::Table => "새 표 번호",
            AutoNumberType::Equation => "새 수식 번호",
            AutoNumberType::TotalPage => return Vec::new(),
        },
        Control::PageNumberPos(_) => "쪽 번호 위치",
        Control::Bookmark(_) => "책갈피",
        Control::IndexMark(_) => "찾아보기",
        Control::Hyperlink(_) => "하이퍼링크",
        Control::Ruby(_) => "덧말",
        Control::CharOverlap(_) => "글자 겹치기",
        Control::PageHide(_) => "감추기",
        Control::HiddenComment(_) => "숨은 설명",
        Control::Equation(_) => "수식",
        Control::Form(_) => "양식 개체",
        Control::Field(field) => return field_kinds(field),
        _ => return Vec::new(),
    };
    vec![kind]
}

/// 필드가 속하는 한컴 갈래. 교정 부호는 묶음 이름 `교정 부호`와 낱 이름을 함께 준다.
fn field_kinds(field: &Field) -> Vec<&'static str> {
    if field.raw_type.as_deref() == Some("PROOFREADING_MARKS_CHANGE") {
        return vec!["교정 부호", "교정 부호:메모 고침표"];
    }
    let kind = match field.field_type {
        _ if field.is_memo() => "메모",
        FieldType::ClickHere => "누름틀",
        FieldType::Date => "현재 날짜",
        FieldType::DocDate => "만든 날짜",
        FieldType::Path => "파일 경로",
        FieldType::Bookmark => "책갈피",
        FieldType::MailMerge => "메일 머지",
        FieldType::CrossRef => "상호 참조",
        FieldType::Formula => "계산식",
        FieldType::Summary => "문서 요약",
        FieldType::UserInfo => "사용자 정보",
        FieldType::Hyperlink => "하이퍼링크",
        FieldType::Memo => "메모",
        FieldType::PrivateInfoSecurity => "개인 정보",
        FieldType::TableOfContents => "차례",
        FieldType::Unknown if field.field_type_str() == "citation" => "인용",
        FieldType::Unknown if field.field_type_str() == "bibliography" => "참고문헌",
        FieldType::Unknown if is_proof_link(field) => {
            return vec!["교정 부호", "교정 부호:자료 연결"]
        }
        FieldType::Unknown => {
            return revision_kind(&field.command)
                .map(|name| vec!["교정 부호", name])
                .unwrap_or_default()
        }
    };
    vec![kind]
}

/// 교정 부호 `자료 연결` 필드인가.
pub(crate) fn is_proof_link(field: &crate::model::control::Field) -> bool {
    crate::serializer::hwpx::field::field_type_attr(field) == "PROOFREADING_MARKS_HYPERLINK"
}

/// 교정 부호 필드의 낱 이름. 한컴 12.30 저장본의 명령(`$Revision<이름>…;`)으로 가른다.
fn revision_kind(command: &str) -> Option<&'static str> {
    let rest = command.strip_prefix("$Revision")?;
    let name_end = rest.find([';', '?']).unwrap_or(rest.len());
    Some(match &rest[..name_end] {
        // 띄움표 묶음은 끝의 번호로 가른다: `$RevisionSign;1;`, `$RevisionSign?내용;15;`.
        "Sign" => match rest.trim_end_matches(';').rsplit(';').next()? {
            "1" => "교정 부호:띄움표",
            "2" => "교정 부호:줄 바꿈표",
            "3" => "교정 부호:줄 비움표",
            "14" => "교정 부호:부호 넣음표",
            "15" => "교정 부호:넣음표",
            _ => return None,
        },
        "SimpleChange" => "교정 부호:고침표",
        "Clipping" => "교정 부호:뺌표",
        "Delete" => "교정 부호:지움표",
        "Attach" => "교정 부호:붙임표",
        "LineAttach" => "교정 부호:줄 붙임표",
        "LineLink" => "교정 부호:줄 이음표",
        "LineTransfer" => "교정 부호:줄 서로 바꿈표",
        "RightMove" => "교정 부호:오른 자리 옮김표",
        "LeftMove" => "교정 부호:왼 자리 옮김표",
        // 나눔표는 첫 번호로 가른다: 자리 바꿈표 안 `;65536;1;`, 줄 서로 바꿈표 안 `;65537;1;`.
        "Split" if rest[name_end..].starts_with(";65537;") => "교정 부호:줄 서로 바꿈 나눔표",
        "Split" => "교정 부호:자리바꿈 나눔표",
        "Sawtooth" => "교정 부호:톱니표",
        "Thinking" => "교정 부호:생각표",
        "Praise" => "교정 부호:칭찬표",
        "Line" => "교정 부호:줄표",
        "Transfer" => "교정 부호:자리 바꿈표",
        _ => return None,
    })
}

/// 지금 훑는 문단의 자리.
struct Place {
    section: usize,
    /// 바탕쪽 안이면 그 바탕쪽 번호.
    master: Option<usize>,
    para: usize,
    path: Vec<ControlCodeStep>,
}

struct Walk<'a> {
    doc: &'a Document,
    kinds: &'a [String],
    /// 문서 전체 지우기: 바탕쪽·숨은 설명 안도 훑는다.
    deep: bool,
    out: Vec<ControlCode>,
}

impl Walk<'_> {
    fn first_wanted(&self, kinds: &[&'static str]) -> Option<&'static str> {
        kinds
            .iter()
            .copied()
            .find(|kind| self.kinds.iter().any(|k| k == kind))
    }

    fn push(&mut self, kinds: &[&'static str], at: &Place, offset: usize, erase: Erase) {
        self.push_wide(kinds, at, offset, erase, 0);
    }

    fn push_wide(
        &mut self,
        kinds: &[&'static str],
        at: &Place,
        offset: usize,
        erase: Erase,
        width: usize,
    ) {
        let Some(kind) = self.first_wanted(kinds) else {
            return;
        };
        let (control, char) = match erase {
            Erase::Control(ci) | Erase::Field(ci) | Erase::Hyperlink(ci, _) => (Some(ci), None),
            Erase::Char(i) => (None, Some(i)),
            _ => (None, None),
        };
        self.out.push(ControlCode {
            kind,
            section: at.section,
            para: at.para,
            path: at.path.clone(),
            offset,
            control,
            char,
            width,
            index_keys: None,
            proof: None,
            erase,
            master: at.master,
        });
    }

    fn paragraph(&mut self, list: &[Paragraph], para: usize, at: &mut Place) {
        let p = &list[para];
        let shape = self
            .doc
            .doc_info
            .para_shapes
            .get(usize::from(p.para_shape_id));
        match shape.map(|s| s.head_type) {
            Some(HeadType::Outline) => self.push(&["개요 문단"], at, 0, Erase::Outline),
            Some(HeadType::Number) => self.push(&["문단 번호 모양"], at, 0, Erase::Numbering),
            _ => {}
        }
        match p.column_type {
            ColumnBreakType::Page if !p.page_break_synthesized => {
                self.push(&["강제 쪽 나눔"], at, 0, Erase::PageBreak)
            }
            ColumnBreakType::MultiColumn => self.push(&["단 나누기"], at, 0, Erase::None),
            _ => {}
        }
        self.push(&["문단 시작"], at, 0, Erase::None);

        // 글자와 컨트롤과 제목 차례 표시를 글 차례로 섞는다. 같은 자리면 표시·컨트롤·글자 차례다.
        let positions = p.control_text_positions();
        let mut items: Vec<(usize, u8, usize)> = p
            .title_marks
            .iter()
            .enumerate()
            .map(|(i, m)| (m.char_idx, 0, i))
            .collect();
        items.extend(
            (0..p.controls.len()).map(|ci| (positions.get(ci).copied().unwrap_or(0), 1, ci)),
        );
        items.extend(
            p.text
                .chars()
                .enumerate()
                .filter(|(_, ch)| matches!(*ch, '\t' | '\n' | '\u{00A0}' | '\u{2007}' | '\u{00AD}'))
                .map(|(i, _)| (i, 2, i)),
        );
        items.sort();
        for (pos, class, index) in items {
            match class {
                0 => {
                    let kind = if p.title_marks[index].ignore {
                        "제목 차례"
                    } else {
                        "차례 숨김"
                    };
                    self.push(&[kind], at, pos, Erase::TitleMark(index));
                }
                1 => self.control(list, para, index, pos, at),
                _ => {
                    let (kind, erase) = match p.text.chars().nth(index) {
                        Some('\t') => ("탭", Erase::Char(index)),
                        Some('\n') => ("강제 줄 나눔", Erase::Char(index)),
                        Some('\u{00A0}') => ("묶음 빈 칸", Erase::Char(index)),
                        Some('\u{2007}') => ("고정폭 빈 칸", Erase::Char(index)),
                        _ => ("[하이픈]", Erase::None),
                    };
                    let width = usize::from(erase != Erase::None);
                    self.push_wide(&[kind], at, pos, erase, width);
                }
            }
        }
        self.push(&["문단 끝"], at, p.text.chars().count(), Erase::None);
    }

    fn control(&mut self, list: &[Paragraph], index: usize, ci: usize, pos: usize, at: &mut Place) {
        let p = &list[index];
        let control = &p.controls[ci];
        // 구역 시작과 같은 자리지만 별도로 찾는다. 프레젠테이션은 조판 부호 지우기 대상이 아니다.
        if at.para == 0
            && at.master.is_none()
            && at.path.is_empty()
            && matches!(control, Control::SectionDef(sd) if sd.presentation.is_some())
        {
            self.push(&["프레젠테이션"], at, pos, Erase::None);
        }
        let kinds = control_kinds(self.doc, control, at);
        if !kinds.is_empty() {
            let erase = match control {
                Control::Field(f) if f.field_type == FieldType::Hyperlink => {
                    Erase::Hyperlink(ci, f.field_id)
                }
                // 짝 범위가 없는 필드는 컨트롤만 지운다.
                Control::Field(_) if p.field_ranges.iter().any(|r| r.control_idx == ci) => {
                    Erase::Field(ci)
                }
                Control::SectionDef(_) => Erase::Section,
                _ => Erase::Control(ci),
            };
            let width = match erase {
                Erase::Control(_) => usize::from(control.is_logical_inline()),
                _ => 0,
            };
            let before = self.out.len();
            self.push_wide(&kinds, at, pos, erase, width);
            if let (Control::IndexMark(mark), Some(code)) = (control, self.out.get_mut(before)) {
                code.index_keys = Some((mark.first_key.clone(), mark.second_key.clone()));
            }
            if let (Control::Field(field), Some("교정 부호")) = (control, kinds.first().copied())
            {
                if let Some(code) = self.out.get_mut(before) {
                    code.proof = proof_range(list, index, ci, field);
                }
            }
        }
        for (cell, area, apply_to, paragraphs) in child_lists(control, self.deep) {
            for i in 0..paragraphs.len() {
                at.path.push(ControlCodeStep {
                    control_index: ci,
                    cell_index: cell,
                    cell_para_index: i,
                    area,
                    apply_to,
                });
                self.paragraph(paragraphs, i, at);
                at.path.pop();
            }
        }
    }
}

/// 문단 목록 `list`의 `index` 문단에서 시작한 교정 부호 필드가 끝나는 자리.
fn proof_range(
    list: &[Paragraph],
    index: usize,
    control: usize,
    field: &Field,
) -> Option<ProofMarkRange> {
    let mark = crate::serializer::hwpx::field::field_type_attr(field)
        .strip_prefix(tags::PROOFREADING_TYPE_PREFIX)?;
    let closed = list[index]
        .field_ranges
        .iter()
        .find(|range| range.control_idx == control)
        .map(|range| (index, range.end_char_idx));
    let (end_para, end) = closed.or_else(|| {
        list.iter().enumerate().skip(index + 1).find_map(|(i, p)| {
            p.orphan_field_ends
                .iter()
                .find(|end| field.field_id != 0 && end.begin_id_ref == field.field_id)
                .map(|end| (i, end.char_idx))
        })
    })?;
    Some(ProofMarkRange {
        mark: mark.to_string(),
        command: field.command.clone(),
        order: field.memo_index,
        end_para,
        end,
        field_id: field.field_id,
        link: (mark == "HYPERLINK")
            .then(|| proof_link_target(&field.command))
            .flatten()
            .map(|command| ProofLink {
                uri: command_uri(&command),
                bookmark: command_bookmark(&command),
                hwp: hwp_link(&command),
                file: file_link(&command),
            }),
    })
}

/// 컨트롤이 품은 문단 목록과 그 셀 번호. 셀 경로 API가 짚는 것만 준다. 숨은 설명은 `deep`일 때만 준다.
pub(super) fn child_lists(
    control: &Control,
    deep: bool,
) -> Vec<(usize, &'static str, Option<u8>, &[Paragraph])> {
    let mut lists: Vec<(usize, &'static str, Option<u8>, &[Paragraph])> = Vec::new();
    match control {
        Control::Table(table) => {
            for (i, cell) in table.cells.iter().enumerate() {
                lists.push((i, "cell", None, &cell.paragraphs));
            }
            if let Some(caption) = &table.caption {
                lists.push((CAPTION_CELL, "caption", None, &caption.paragraphs));
            }
        }
        Control::Shape(shape) => {
            for i in 0..shape.textbox_shape_count() {
                if let Some(text_box) = crate::document_core::helpers::get_textbox_at(shape, i) {
                    lists.push((i, "textBox", None, &text_box.paragraphs));
                }
            }
            if let Some(caption) = DocumentCore::shape_caption_ref(shape) {
                lists.push((CAPTION_CELL, "caption", None, &caption.paragraphs));
            }
        }
        Control::Picture(picture) => {
            if let Some(caption) = &picture.caption {
                lists.push((0, "caption", None, &caption.paragraphs));
            }
        }
        Control::Equation(eq) => {
            if let Some(caption) = &eq.caption {
                lists.push((0, "caption", None, &caption.paragraphs));
            }
        }
        Control::Footnote(note) => lists.push((0, "footnote", None, &note.paragraphs)),
        Control::Endnote(note) => lists.push((0, "endnote", None, &note.paragraphs)),
        Control::Header(h) => lists.push((
            0,
            "header",
            Some(crate::document_core::header_footer_apply_to_u8(h.apply_to)),
            &h.paragraphs,
        )),
        Control::Footer(f) => lists.push((
            0,
            "footer",
            Some(crate::document_core::header_footer_apply_to_u8(f.apply_to)),
            &f.paragraphs,
        )),
        Control::HiddenComment(comment) if deep => {
            lists.push((0, "hiddenComment", None, &comment.paragraphs))
        }
        _ => {}
    }
    lists
}

fn code_target(code: &ControlCode, steps: &[Step]) -> HyperlinkTarget {
    HyperlinkTarget {
        section: code.section,
        para: code.para,
        cell_path: steps.to_vec(),
    }
}

/// 여는 표지를 걷은 필드의 끝 표지를 뒤 문단에서 찾아 걷는다.
fn drop_field_end(after: &mut [Paragraph], field_id: u32) {
    for p in after {
        let end = (p.orphan_field_ends.iter()).position(|end| end.begin_id_ref == field_id);
        if let (true, Some(end)) = (field_id != 0, end) {
            return p.remove_orphan_field_end(end);
        }
    }
}

impl DocumentCore {
    /// 본문 문단에서 글자 자리 표지(U+FFFC)를 차지한 쪽 부호(감추기·새 번호·쪽 번호 위치·숨은 설명)를
    /// 표지 없이 같은 자리에 둔다. HWP3에서 바꾼 문단의 글을 지워도 쪽 부호가 문단에 남게 한다.
    /// 한컴처럼 문자열을 표로 바꿀 때 쪽 부호를 표 문단에 남기려고 쓴다. 반환: `{"ok":true,"count":n}`.
    pub fn release_page_code_markers_native(
        &mut self,
        section_idx: usize,
        para_idx: usize,
    ) -> Result<String, HwpError> {
        let section = self
            .document
            .sections
            .get_mut(section_idx)
            .ok_or_else(|| HwpError::RenderError(format!("구역 {section_idx} 범위 초과")))?;
        let paragraph = section
            .paragraphs
            .get_mut(para_idx)
            .ok_or_else(|| HwpError::RenderError(format!("문단 {para_idx} 범위 초과")))?;
        let count = paragraph.release_control_markers(|control| {
            matches!(
                control,
                Control::NewNumber(_)
                    | Control::PageNumberPos(_)
                    | Control::PageHide(_)
                    | Control::HiddenComment(_)
            )
        });
        if count > 0 {
            section.raw_stream = None;
            self.reflow_paragraph(section_idx, para_idx);
            self.recompose_section(section_idx);
            self.paginate_if_needed();
        }
        Ok(format!("{{\"ok\":true,\"count\":{count}}}"))
    }

    /// `kinds`(한컴 목록 이름) 갈래의 조판 부호 자리를 문서 차례로 준다.
    pub fn control_codes_native(&self, kinds: &[String]) -> Vec<ControlCode> {
        self.control_codes_walk(kinds, false)
    }

    /// [`Self::control_codes_native`]에 바탕쪽(`master`)과 숨은 설명 안 자리를 더한 목록.
    /// [`Self::erase_control_codes_deep_native`]의 차례 번호가 이 목록을 가리킨다.
    pub fn control_codes_deep_native(&self, kinds: &[String]) -> Vec<ControlCode> {
        self.control_codes_walk(kinds, true)
    }

    /// 본문 캐럿에 제목 차례를 표시하거나, 문단 처음에 차례 숨김 표시를 넣는다.
    pub fn insert_title_mark_native(
        &mut self,
        section: usize,
        para: usize,
        char_offset: usize,
        hidden: bool,
    ) -> Result<bool, HwpError> {
        self.insert_title_mark_at_native(section, para, &[], char_offset, hidden)
    }

    /// 본문·표 칸·글상자·캡션의 해당 문단에 제목 차례나 차례 숨김 표시를 넣는다.
    pub fn insert_title_mark_at_native(
        &mut self,
        section: usize,
        para: usize,
        steps: &[Step],
        char_offset: usize,
        hidden: bool,
    ) -> Result<bool, HwpError> {
        let host = self.code_paragraph_mut(section, para, steps)?;
        let offset = if hidden { 0 } else { char_offset };
        if offset > host.text.chars().count() || offset > host.char_offsets.len() {
            return Err(HwpError::RenderError(
                "제목 차례 위치를 확인해 주세요".into(),
            ));
        }
        if !host.insert_title_mark(offset, !hidden) {
            return Ok(false);
        }
        self.refresh_section_native(section)?;
        Ok(true)
    }

    /// 한컴 색인 표시 고치기: 조판 부호 자리(`steps` 경로 문단, 빈 경로면 본문 문단)의 `control` 찾아보기 낱말을 바꾼다.
    pub fn set_index_mark_native(
        &mut self,
        section: usize,
        para: usize,
        steps: &[Step],
        control: usize,
        first: &str,
        second: &str,
    ) -> Result<(), HwpError> {
        let (first, second) = crate::document_core::queries::index_mark_keys(first, second)?;
        let host = self.code_paragraph_mut(section, para, steps)?;
        let Some(Control::IndexMark(mark)) = host.controls.get_mut(control) else {
            return Err(HwpError::RenderError("색인 표시가 아닙니다".into()));
        };
        mark.first_key = first;
        mark.second_key = second;
        // 보이지 않는 표시라 조판은 그대로다. 원본 스트림만 버려 저장기가 새 낱말을 쓰게 한다.
        if let Some(&(control, _, _)) = steps.first() {
            self.mark_cell_control_dirty(section, para, control);
        }
        self.document.sections[section].raw_stream = None;
        Ok(())
    }

    /// `deep`이면 바탕쪽·숨은 설명 안 자리도 준다(문서 전체 지우기).
    fn control_codes_walk(&self, kinds: &[String], deep: bool) -> Vec<ControlCode> {
        let mut walk = Walk {
            doc: &self.document,
            kinds,
            deep,
            out: Vec::new(),
        };
        for (section, s) in self.document.sections.iter().enumerate() {
            let mut at = Place {
                section,
                master: None,
                para: 0,
                path: Vec::new(),
            };
            if !s.section_def.master_pages.is_empty() {
                walk.push(&["바탕쪽"], &at, 0, Erase::MasterPages);
            }
            if deep {
                for (slot, master) in s.section_def.master_pages.iter().enumerate() {
                    at.master = Some(slot);
                    for para in 0..master.paragraphs.len() {
                        at.para = para;
                        walk.paragraph(&master.paragraphs, para, &mut at);
                    }
                }
                at.master = None;
            }
            for para in 0..s.paragraphs.len() {
                at.para = para;
                walk.paragraph(&s.paragraphs, para, &mut at);
            }
        }
        walk.out
    }

    /// `kinds` 갈래의 조판 부호를 지운다. `indices`가 있으면 [`Self::control_codes_native`]가 준
    /// 차례 번호 가운데 그것만 지운다. 지운 수를 돌려준다.
    pub fn erase_control_codes_native(
        &mut self,
        kinds: &[String],
        indices: Option<&[usize]>,
    ) -> Result<usize, HwpError> {
        self.erase_control_codes_walk(kinds, indices, indices.is_none())
    }

    /// [`Self::control_codes_deep_native`]가 준 차례 번호의 자리만 지운다(바탕쪽 안 코드 하나 따위).
    pub fn erase_control_codes_deep_native(
        &mut self,
        kinds: &[String],
        indices: &[usize],
    ) -> Result<usize, HwpError> {
        self.erase_control_codes_walk(kinds, Some(indices), true)
    }

    fn erase_control_codes_walk(
        &mut self,
        kinds: &[String],
        indices: Option<&[usize]>,
        deep: bool,
    ) -> Result<usize, HwpError> {
        let all = self.control_codes_walk(kinds, deep);
        let chosen: Vec<&ControlCode> = all
            .iter()
            .enumerate()
            .filter(|(i, code)| {
                code.erase != Erase::None && indices.is_none_or(|list| list.contains(i))
            })
            .map(|(_, code)| code)
            .collect();
        // 지울 컨트롤 안의 자리는 그 컨트롤과 함께 사라진다.
        let targets: Vec<&ControlCode> = chosen
            .iter()
            .copied()
            .filter(|code| !chosen.iter().any(|outer| outer.contains(code)))
            .collect();
        let mut body: Vec<(usize, usize)> = Vec::new();
        let mut nested: Vec<(usize, usize, Vec<Step>)> = Vec::new();
        let mut notes: Vec<usize> = Vec::new();
        let mut sections: Vec<usize> = Vec::new();
        let mut merges: Vec<usize> = Vec::new();
        let mut masters: Vec<usize> = Vec::new();
        // 지운 바탕쪽 안 자리 (구역, 바탕쪽, 바탕쪽 문단, 그 문단 자체의 자리인가).
        let mut master_edits: Vec<(usize, usize, usize, bool)> = Vec::new();
        let mut styles_changed = false;
        let mut renumber = false;
        // 마지막 개체와 함께 사라진 메모 (그 문단의 자리, 메모의 컨트롤 번호).
        let mut gone_memos: Vec<(&ControlCode, usize)> = Vec::new();
        // 뒤에서부터 지워야 앞 자리의 컨트롤·글자 번호가 그대로다. 메모가 함께 사라지면 그 뒤 번호만 당긴다.
        // 메모와 그 개체 사이에 든 떠 있는 표·글상자의 번호도 당겨지므로 안쪽 자리를 먼저 지운다.
        let mut order: Vec<&ControlCode> = targets.iter().rev().copied().collect();
        order.sort_by_key(|code| std::cmp::Reverse(code.path.len()));
        for code in order {
            let steps = code.steps();
            let mut erase = code.erase;
            if let Erase::Control(ci) | Erase::Field(ci) | Erase::Hyperlink(ci, _) = &mut erase {
                let memos = (gone_memos.iter()).filter(|(at, _)| at.shares_paragraph(code));
                let before: Vec<usize> = memos.map(|&(_, memo)| memo).collect();
                if before.contains(ci) {
                    continue;
                }
                *ci -= before.iter().filter(|&memo| memo < ci).count();
            }
            // 이번에 이 문단에서 사라지는 컨트롤 번호
            let mut gone: Vec<usize> = Vec::new();
            match erase {
                Erase::Section => {
                    merges.push(code.section);
                    continue;
                }
                Erase::MasterPages => {
                    masters.push(code.section);
                    continue;
                }
                // 바탕쪽 하이퍼링크는 하이퍼링크 주소 API가 짚지 못해 필드만 푼다. 끝 표지를 잃은 링크도 같다.
                Erase::Hyperlink(ci, field_id)
                    if code.master.is_some()
                        || self.link_unpaired(code, &steps, ci, field_id)? =>
                {
                    let (list, index) = self.code_list_at(code, &steps)?;
                    let para = &mut list[index];
                    if !para.unwrap_field_control(ci) && !para.remove_unclosed_field_begin(ci) {
                        return Err(HwpError::InvalidField(
                            "필드 자리를 확인할 수 없습니다".into(),
                        ));
                    }
                    drop_field_end(&mut list[index + 1..], field_id);
                }
                Erase::Hyperlink(_, field_id) => {
                    let target = code_target(code, &steps);
                    self.remove_hyperlink_with_format_native(&target, field_id, true)?;
                    styles_changed = true;
                }
                Erase::Outline | Erase::Numbering => {
                    let outline = code.erase == Erase::Outline;
                    let base = self.code_paragraph_at(code, &steps)?.para_shape_id;
                    // 한컴 12.30은 개요 문단을 바탕글 스타일과 그 문단 모양으로 바꾸고,
                    // 문단 번호는 번호만 뗀다.
                    let shape_id = if outline {
                        self.document
                            .doc_info
                            .styles
                            .first()
                            .map_or(0, |style| style.para_shape_id)
                    } else {
                        self.document.find_or_create_para_shape(
                            base,
                            &crate::model::style::ParaShapeMods {
                                head_type: Some(HeadType::None),
                                ..Default::default()
                            },
                        )
                    };
                    let para = self.code_paragraph_at(code, &steps)?;
                    if outline {
                        para.style_id = 0;
                    }
                    para.para_shape_id = shape_id;
                    para.invalidate_layout_inputs();
                    styles_changed = true;
                }
                erase => {
                    let master = code.master.is_some();
                    let para = self.code_paragraph_at(code, &steps)?;
                    match erase {
                        Erase::Control(ci) => {
                            if let Control::Footnote(_) | Control::Endnote(_) = para.controls[ci] {
                                notes.push(code.section);
                            }
                            let (mut removed, memos) = para.remove_control_and_memos(ci);
                            gone.extend(&memos);
                            gone_memos.extend(memos.into_iter().map(|memo| (code, memo)));
                            para.invalidate_layout_inputs();
                            renumber = renumber
                                || (!master
                                    && super::clipboard::erases_object_numbers(&mut removed));
                            match &removed {
                                Control::Table(table) => {
                                    let key = super::super::TableTextReflowKey::from_table(table);
                                    self.render_normalization.text_reflowed_tables.remove(&key);
                                }
                                // 여러 문단에 걸친 필드는 뒤 문단의 끝 표지도 걷는다(글은 남는다).
                                Control::Field(field) if field.field_id != 0 && !master => {
                                    if let Some((section, para, steps)) = self
                                        .remove_orphan_field_end(
                                            code.section,
                                            code.para,
                                            &steps,
                                            field.field_id,
                                        )
                                    {
                                        sections.push(section);
                                        if steps.is_empty() {
                                            body.push((section, para));
                                        } else {
                                            nested.push((section, para, steps));
                                        }
                                    }
                                }
                                Control::Field(field) if field.field_id != 0 => {
                                    let id = field.field_id;
                                    let (list, index) = self.code_list_at(code, &steps)?;
                                    drop_field_end(&mut list[index + 1..], id);
                                }
                                _ => {}
                            }
                        }
                        Erase::Field(ci) => {
                            if !para.unwrap_field_control(ci) {
                                return Err(HwpError::InvalidField(
                                    "필드 자리를 확인할 수 없습니다".into(),
                                ));
                            }
                        }
                        Erase::Char(i) => {
                            para.delete_text_at(i, 1);
                        }
                        Erase::TitleMark(i) => para.remove_title_mark(i),
                        Erase::PageBreak => {
                            para.column_type = ColumnBreakType::None;
                            para.raw_break_type = 0;
                            para.invalidate_layout_inputs();
                        }
                        _ => {}
                    }
                }
            }
            // 패스스루 저장을 끊어 지운 결과가 저장에 남게 한다.
            self.document.sections[code.section].raw_stream = None;
            sections.push(code.section);
            // 바탕쪽은 머리말·꼬리말 편집 API처럼 다시 짜고 구역 정의에 맞춘다(활성 누름틀이 없다).
            if let Some(slot) = code.master {
                master_edits.push((code.section, slot, code.para, steps.is_empty()));
                continue;
            }
            if let Erase::Control(removed) | Erase::Field(removed) | Erase::Hyperlink(removed, _) =
                erase
            {
                gone.push(removed);
                let pull = |index: usize| {
                    (!gone.contains(&index))
                        .then(|| index - gone.iter().filter(|&&other| other < index).count())
                };
                Self::remap_active_field_control(
                    &mut self.active_field,
                    code.section,
                    code.para,
                    &steps,
                    pull,
                );
                // 이미 지운 안쪽 문단을 다시 짤 때 쓸 경로도 당긴다.
                nested.retain_mut(|(section, para, path)| {
                    let inside = (*section, *para) == (code.section, code.para)
                        && path.len() > steps.len()
                        && path.starts_with(&steps);
                    let owner = inside.then(|| &mut path[steps.len()].0);
                    owner.is_none_or(|owner| pull(*owner).map(|index| *owner = index).is_some())
                });
            }
            if steps.is_empty() {
                body.push((code.section, code.para));
            } else {
                nested.push((code.section, code.para, steps));
            }
        }
        if styles_changed {
            self.rebuild_resolved_styles();
        }
        master_edits.sort_unstable();
        master_edits.dedup();
        for &(section, slot, para, top) in &master_edits {
            let apply_to = crate::document_core::MASTER_PAGE_APPLY_BASE + slot as u8;
            if top {
                self.reflow_hf_paragraph(section, true, apply_to, para);
            }
        }
        for &(section, ..) in &master_edits {
            self.sync_section_def_controls_from_section(section);
        }
        if renumber {
            self.refresh_object_numbers(None);
        }
        self.reflow_after_code_erase(body, nested, &sections);
        notes.sort_unstable();
        notes.dedup();
        for section in notes {
            self.renumber_footnotes_in_section(section);
            self.refresh_endnote_numbers(section);
            self.refresh_footnote_numbers(section);
        }
        masters.sort_unstable();
        masters.dedup();
        for section in masters {
            let count = self.document.sections[section]
                .section_def
                .master_pages
                .len();
            for slot in (0..count).rev() {
                let apply_to = crate::document_core::MASTER_PAGE_APPLY_BASE + slot as u8;
                self.delete_master_page_native(section, apply_to)?;
            }
        }
        // 구역 합치기는 뒤 구역의 문단 번호를 바꾸므로 맨 뒤에 한다.
        merges.sort_unstable();
        merges.dedup();
        self.merge_section_list(&merges)?;
        self.paginate_if_needed();
        self.invalidate_page_tree_cache();
        Ok(targets.len())
    }

    /// 여러 문단에 걸친 필드의 고아 끝 표지를 같은 문단 목록의 뒤 문단에서 찾아 걷는다.
    /// 걷은 문단의 자리(본문이면 빈 경로)를 돌려준다.
    fn remove_orphan_field_end(
        &mut self,
        section: usize,
        para: usize,
        steps: &[Step],
        field_id: u32,
    ) -> Option<(usize, usize, Vec<Step>)> {
        let owns = |p: &Paragraph| {
            p.orphan_field_ends
                .iter()
                .position(|end| end.begin_id_ref == field_id)
        };
        let Some(&(ctrl, cell, inner)) = steps.last() else {
            // 본문 필드는 구역을 넘어 닫힐 수 있다.
            for s in section..self.document.sections.len() {
                let first = if s == section { para + 1 } else { 0 };
                let paragraphs = &mut self.document.sections[s].paragraphs;
                for (p, paragraph) in paragraphs.iter_mut().enumerate().skip(first) {
                    if let Some(index) = owns(paragraph) {
                        paragraph.remove_orphan_field_end(index);
                        return Some((s, p, Vec::new()));
                    }
                }
            }
            return None;
        };
        let list = self
            .get_cell_paragraphs_mut_by_path(section, para, steps)
            .ok()?;
        for (p, paragraph) in list.iter_mut().enumerate().skip(inner + 1) {
            if let Some(index) = owns(paragraph) {
                paragraph.remove_orphan_field_end(index);
                let mut path = steps.to_vec();
                *path.last_mut()? = (ctrl, cell, p);
                return Some((section, para, path));
            }
        }
        None
    }

    /// 조판 부호 자리의 문단. 바탕쪽 안 자리는 그 바탕쪽 문단에서 경로를 따라간다.
    fn code_paragraph_at(
        &mut self,
        code: &ControlCode,
        steps: &[Step],
    ) -> Result<&mut Paragraph, HwpError> {
        let (list, index) = self.code_list_at(code, steps)?;
        Ok(&mut list[index])
    }

    /// 조판 부호 자리의 문단이 든 목록과 그 안 번호.
    fn code_list_at(
        &mut self,
        code: &ControlCode,
        steps: &[Step],
    ) -> Result<(&mut [Paragraph], usize), HwpError> {
        let missing = || HwpError::RenderError("조판 부호 문단을 찾을 수 없습니다".into());
        let index = steps.last().map_or(code.para, |step| step.2);
        let list = match code.master {
            None if steps.is_empty() => {
                let section = self.document.sections.get_mut(code.section);
                &mut section.ok_or_else(missing)?.paragraphs
            }
            None => self.get_cell_paragraphs_mut_by_path(code.section, code.para, steps)?,
            Some(slot) => {
                let roots = &mut self.master_page_mut(code.section, slot)?.paragraphs;
                match steps {
                    [] => roots,
                    _ => {
                        let root = roots.get_mut(code.para).ok_or_else(missing)?;
                        Self::paragraphs_by_path_from(root, steps)?
                    }
                }
            }
        };
        if index >= list.len() {
            return Err(missing());
        }
        Ok((list, index))
    }

    /// 여는 표지만 남아 하이퍼링크 API가 짚지 못하는 링크인가.
    fn link_unpaired(
        &mut self,
        code: &ControlCode,
        steps: &[Step],
        control: usize,
        field_id: u32,
    ) -> Result<bool, HwpError> {
        let (list, index) = self.code_list_at(code, steps)?;
        if (list[index].field_ranges.iter()).any(|range| range.control_idx == control) {
            return Ok(false);
        }
        Ok(self
            .link_span(&code_target(code, steps), field_id)?
            .is_none())
    }

    pub(crate) fn code_paragraph_mut(
        &mut self,
        section: usize,
        para: usize,
        steps: &[Step],
    ) -> Result<&mut Paragraph, HwpError> {
        match steps.last() {
            None => self
                .document
                .sections
                .get_mut(section)
                .and_then(|s| s.paragraphs.get_mut(para))
                .ok_or_else(|| HwpError::RenderError("조판 부호 문단을 찾을 수 없습니다".into())),
            Some(&(_, _, inner)) => self
                .get_cell_paragraphs_mut_by_path(section, para, steps)?
                .get_mut(inner)
                .ok_or_else(|| HwpError::RenderError("조판 부호 문단을 찾을 수 없습니다".into())),
        }
    }

    /// 지운 문단의 줄을 다시 짜고 구역을 다시 조판한다.
    pub(crate) fn reflow_after_code_erase(
        &mut self,
        mut body: Vec<(usize, usize)>,
        mut nested: Vec<(usize, usize, Vec<Step>)>,
        sections: &[usize],
    ) {
        body.sort_unstable();
        body.dedup();
        let mut starts: std::collections::BTreeMap<usize, (usize, Option<i32>)> =
            Default::default();
        for &(section, para) in &body {
            let end = crate::renderer::composer::paragraph_flow_end(
                &self.document.sections[section].paragraphs[para],
            );
            starts.entry(section).or_insert((para, end));
            self.reflow_paragraph(section, para);
        }
        for (section, (start, end)) in starts {
            let hwp3 = self.document.layout_profile().hwp3_layout();
            crate::renderer::composer::recalculate_section_vpos(
                &mut self.document.sections[section].paragraphs,
                start,
                None,
                end,
                &self.styles,
                self.dpi,
                hwp3,
            );
        }
        nested.sort_unstable();
        nested.dedup();
        let mut lists: std::collections::BTreeMap<(usize, usize, Vec<Step>), usize> =
            Default::default();
        for (section, para, path) in &nested {
            let Some(&(_, _, inner)) = path.last() else {
                continue;
            };
            self.reflow_cell_paragraph_by_path(*section, *para, path, inner);
            let mut list = path.clone();
            if let Some(last) = list.last_mut() {
                last.2 = 0;
            }
            lists
                .entry((*section, *para, list))
                .and_modify(|start| *start = (*start).min(inner))
                .or_insert(inner);
        }
        for ((section, para, path), start) in lists {
            self.recalculate_cell_paragraph_vpos_by_path(section, para, &path, start, None);
        }
        let mut sections = sections.to_vec();
        sections.sort_unstable();
        sections.dedup();
        // 구역을 통째로 다시 재면 표 높이를 직전에 잰 값과 견줄 수 없다. 칸을 고친 문단은 그 전에 쪽을 나눠 맞춘다.
        if !sections.is_empty() && !nested.is_empty() {
            for &(section, para, _) in &nested {
                self.recompose_cell_host(section, para);
            }
            self.paginate();
        }
        for section in sections {
            self.document.sections[section].raw_stream = None;
            self.recompose_section(section);
        }
    }
}

#[cfg(test)]
mod control_code_tests {
    use super::*;
    use crate::model::presentation::Presentation;
    use crate::model::style::{Fill, FillType, SolidFill};

    const PNG: &[u8] = &[
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 4,
        0, 0, 0, 181, 28, 12, 2, 0, 0, 0, 11, 73, 68, 65, 84, 120, 218, 99, 252, 255, 31, 0, 3, 3,
        2, 0, 239, 191, 151, 217, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    ];

    #[test]
    fn video_control_code_retains_source_and_preview_and_erases_only_video() {
        use crate::model::bin_data::BinData;
        use crate::model::image::VideoSource;
        let web = "https://example.invalid/movie?x=1&b=2";
        for local in [true, false] {
            let mut doc = DocumentCore::new_empty();
            doc.create_blank_document_native().unwrap();
            doc.insert_text_native(0, 0, 0, "앞뒤").unwrap();
            doc.insert_picture_native(
                0,
                0,
                1,
                &[],
                PNG,
                7500,
                4500,
                1,
                1,
                "png",
                "표지",
                None,
                None,
            )
            .unwrap();
            let items = &mut doc.document.doc_info.bin_data_list;
            let source = if local {
                items.push(BinData {
                    data_type: BinDataType::Link,
                    abs_path: Some("no-video.avi".into()),
                    ..Default::default()
                });
                VideoSource::Local(items.len() as u16)
            } else {
                VideoSource::Web(web.into())
            };
            let pic = doc.document.sections[0].paragraphs[0]
                .controls
                .iter_mut()
                .find_map(|c| {
                    if let Control::Picture(p) = c {
                        Some(p)
                    } else {
                        None
                    }
                })
                .unwrap();
            pic.set_video(source, pic.image_attr.bin_data_id);
            for bytes in [
                doc.export_hwp_native().unwrap(),
                doc.export_hwpx_native().unwrap(),
            ] {
                let mut copy = DocumentCore::from_bytes(&bytes).unwrap();
                copy.document.sections[0].raw_stream = None;
                for bytes in [
                    copy.export_hwp_with_adapter_snapshot().unwrap(),
                    copy.export_hwpx_native().unwrap(),
                ] {
                    let mut opened = DocumentCore::from_bytes(&bytes).unwrap();
                    let kinds = ["동영상".to_owned()];
                    assert_eq!(opened.control_codes_native(&kinds).len(), 1);
                    assert!(opened.control_codes_native(&["그림".into()]).is_empty());
                    let video = opened.document.sections[0].paragraphs[0]
                        .controls
                        .iter()
                        .find_map(|c| {
                            if let Control::Picture(p) = c {
                                Some(p)
                            } else {
                                None
                            }
                        })
                        .unwrap();
                    let bin =
                        |id: u16| &opened.document.doc_info.bin_data_list[usize::from(id) - 1];
                    assert_eq!(
                        bin(video.image_attr.bin_data_id).extension.as_deref(),
                        Some("png")
                    );
                    match video.video.as_deref().unwrap() {
                        VideoSource::Local(id) => {
                            assert!(local);
                            assert_eq!(bin(*id).abs_path.as_deref(), Some("no-video.avi"));
                        }
                        VideoSource::Web(tag) => {
                            assert!(!local);
                            assert_eq!(tag, web);
                        }
                    }
                    assert_eq!(opened.erase_control_codes_native(&kinds, None).unwrap(), 1);
                    assert!(opened.control_codes_native(&kinds).is_empty());
                    assert_eq!(opened.document.sections[0].paragraphs[0].text, "앞뒤");
                }
            }
        }
    }

    #[test]
    fn presentation_image_and_sound_keep_distinct_data_through_both_formats() {
        use crate::model::bin_data::{BinData, BinDataBytes, BinDataContent};
        use crate::model::style::{ImageFill, ImageFillMode};
        const WAV: &[u8] = &[
            82, 73, 70, 70, 38, 0, 0, 0, 87, 65, 86, 69, 102, 109, 116, 32, 16, 0, 0, 0, 1, 0, 1,
            0, 64, 31, 0, 0, 128, 62, 0, 0, 2, 0, 16, 0, 100, 97, 116, 97, 2, 0, 0, 0, 0, 0,
        ];
        let mut doc = DocumentCore::new_empty();
        doc.create_blank_document_native().unwrap();
        for (storage_id, ext, bytes) in [(1, "png", PNG), (2, "wav", WAV)] {
            doc.document.doc_info.bin_data_list.push(BinData {
                attr: 1,
                data_type: BinDataType::Embedding,
                storage_id,
                extension: Some(ext.into()),
                ..Default::default()
            });
            doc.document.bin_data_content.push(BinDataContent {
                id: storage_id,
                extension: ext.into(),
                data: BinDataBytes::from_shared(bytes),
            });
        }
        let settings = Box::new(Presentation {
            sound_id_ref: "image2".into(),
            fill: Fill {
                fill_type: FillType::Image,
                image: Some(ImageFill {
                    fill_mode: ImageFillMode::Center,
                    bin_data_id: 1,
                    brightness: 25,
                    contrast: -10,
                    effect: 1,
                }),
                alpha: 55,
                ..Fill::default()
            },
            ..Presentation::default()
        });
        let section = &mut doc.document.sections[0];
        section.section_def.presentation = Some(settings.clone());
        for ctrl in &mut section.paragraphs[0].controls {
            if let Control::SectionDef(sd) = ctrl {
                sd.presentation = Some(settings.clone());
            }
        }
        let mut copy = doc;
        for hwpx in [true, false, true] {
            let bytes = if hwpx {
                copy.export_hwpx_native().unwrap()
            } else {
                copy.export_hwp_native().unwrap()
            };
            copy = DocumentCore::from_bytes(&bytes).unwrap();
            assert_eq!(
                copy.document.sections[0].section_def.presentation.as_ref(),
                Some(&settings)
            );
            assert_eq!(copy.control_codes_native(&["프레젠테이션".into()]).len(), 1);
            for (id, expected) in [(1, PNG), (2, WAV)] {
                let entry = copy
                    .document
                    .bin_data_content
                    .iter()
                    .find(|b| b.id == id)
                    .unwrap();
                assert_eq!(entry.data.load(), expected);
            }
        }
        // 쪽 모양을 유지해 끼워 넣을 때 대상의 첫 자료는 이미 같은 효과음이다.
        // 배경 그림은 둘째로 옮기고 효과음은 첫째를 다시 써 두 참조가 뒤바뀌지 않아야 한다.
        let mut target = DocumentCore::new_empty();
        target.create_blank_document_native().unwrap();
        // HWPX의 원본 레코드에는 HWP용 내장 자료 속성이 없다. 앱과 같은 경로로 등록한다.
        assert_eq!(target.register_image_data_native(WAV, "wav"), 1);
        target
            .import_section_layout_native(copy.document(), 0, 1, false)
            .unwrap();
        assert_eq!(target.document.bin_data_content.len(), 2);
        assert_eq!(target.document.bin_data_content[0].data.load(), WAV);
        assert_eq!(target.document.bin_data_content[1].data.load(), PNG);
        for (format, bytes) in [
            ("HWP", target.export_hwp_native().unwrap()),
            ("HWPX", target.export_hwpx_native().unwrap()),
        ] {
            let opened = DocumentCore::from_bytes(&bytes).unwrap();
            let show = opened.document.sections[1]
                .section_def
                .presentation
                .as_ref()
                .unwrap();
            assert_eq!(show.sound_bin_id(), Some(1));
            assert_eq!(show.fill.image.as_ref().unwrap().bin_data_id, 2);
            assert_eq!(
                opened.document.bin_data_content[0].data.load(),
                WAV,
                "{format}"
            );
            assert_eq!(
                opened.document.bin_data_content[1].data.load(),
                PNG,
                "{format}"
            );
        }
        // 찾지 못한 참조를 대상 문서의 자료로 잘못 연결하거나 일부만 더하지 않는다.
        for invalid in ["image99", "unknown"] {
            copy.document.sections[0]
                .section_def
                .presentation
                .as_mut()
                .unwrap()
                .sound_id_ref = invalid.into();
            assert!(target
                .import_section_layout_native(copy.document(), 0, 2, false)
                .is_err());
            assert_eq!(target.document.sections.len(), 2);
            assert_eq!(target.document.bin_data_content.len(), 2);
        }
    }

    #[test]
    fn presentation_is_a_find_only_section_property_in_both_formats() {
        let mut doc = DocumentCore::new_empty();
        doc.create_blank_document_native().unwrap();
        doc.document.sections[0].paragraphs[0].insert_text_at(0, "앞뒤");
        doc.split_section_native(0, 0, 1).unwrap();
        let kinds = ["프레젠테이션".to_owned()];
        assert!(doc.control_codes_native(&kinds).is_empty());
        let settings = Box::new(Presentation {
            effect: "moveRight".into(),
            new_section: true,
            auto_show: true,
            show_time: 17,
            fill: Fill {
                fill_type: FillType::Solid,
                solid: Some(SolidFill {
                    background_color: 0x563412,
                    pattern_color: 0x547698,
                    pattern_type: 1,
                }),
                alpha: 30,
                ..Fill::default()
            },
            ..Presentation::default()
        });
        let section = &mut doc.document.sections[1];
        section.section_def.presentation = Some(settings.clone());
        for ctrl in &mut section.paragraphs[0].controls {
            if let Control::SectionDef(sd) = ctrl {
                sd.presentation = Some(settings.clone());
            }
        }
        for bytes in [
            doc.export_hwp_native().unwrap(),
            doc.export_hwpx_native().unwrap(),
        ] {
            let mut copy = DocumentCore::from_bytes(&bytes).unwrap();
            let positions = copy.control_codes_native(&kinds);
            assert_eq!(positions.len(), 1);
            assert_eq!(
                (positions[0].section, positions[0].para, positions[0].offset),
                (1, 0, 0)
            );
            assert_eq!(copy.control_codes_native(&["구역 시작".into()]).len(), 1);
            assert_eq!(copy.erase_control_codes_native(&kinds, None).unwrap(), 0);
            assert_eq!(
                copy.erase_control_codes_deep_native(&kinds, &[0]).unwrap(),
                0
            );
            copy.document.sections[1].raw_stream = None;
            for result in [
                copy.export_hwp_native().unwrap(),
                copy.export_hwpx_native().unwrap(),
            ] {
                let reopened = DocumentCore::from_bytes(&result).unwrap();
                assert_eq!(
                    reopened.document.sections[1]
                        .section_def
                        .presentation
                        .as_ref(),
                    Some(&settings)
                );
                assert_eq!(reopened.control_codes_native(&kinds).len(), 1);
            }
        }
    }
}
