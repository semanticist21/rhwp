//! 한컴 보안 > 개인 정보 보호(한컴 Windows 한글 2022·2024, 한컴 12.30 Mac에는 메뉴가 없다).
//!
//! 보호한 글은 `%cpr`(HWPX `PRIVATE_INFO`) 필드로 감싸고 글자마다 보호 문자로 바꾼다. 원래 글은
//! 필드 명령에 암호화해 둔다. 한컴 12.30 Mac `HwpApp`(`CHwpFieldPrivateInfoSecurity`)에서 읽은 형식이다.
//!
//! - 명령: `PrivateInfo:set:N:EncryptMode:int:4 EncryptLength:int:L DecryptLength:int:D
//!   EncryptString:wstring:n:<base64> MarkChar:wstring:1:<보호 문자> `.
//! - 평문은 `Hwp Private Information Security;` 뒤에 보호한 글자(제어 문자 0x1f 이하를 뺀 것)를
//!   UTF-16LE로 이은 것이다. 0으로 16바이트 배수까지 채워 문서 암호와 같은 HWP 암호 버전 4(AES-128
//!   1비트 CFB, `HENCreate`)로 암호화하고, 72글자마다 줄을 바꾸는 base64로 적는다. `EncryptLength`는
//!   암호문 바이트 수, `DecryptLength`는 평문 UTF-16 글자 수다. 암호는 따로 저장하지 않고, 풀어 본
//!   평문이 머리말로 시작하는지로 맞는지 가린다.
//! - 보호를 풀면 필드 안의 보이는 글자를 차례로 평문의 글자로 되돌리고 필드를 걷는다.

use base64::Engine as _;

use super::control_codes::{child_lists, ControlCodeStep};
use crate::document_core::queries::field_query::raw_slot_gaps;
use crate::document_core::DocumentCore;
use crate::error::HwpError;
use crate::model::control::{Control, Field, FieldType};
use crate::model::paragraph::Paragraph;
use crate::parser::tags;

/// 풀어 본 평문의 머리말. 이것으로 암호가 맞는지 가린다.
const PREFIX: &str = "Hwp Private Information Security;";
/// 한컴 평문 버퍼(1057 UTF-16 글자)에 머리말과 함께 들어가는 글자 수.
const MAX_PROTECTED_UNITS: usize = 1024;
/// 보호 문자를 고르지 않았을 때 한컴이 쓰는 문자.
pub const DEFAULT_MARK: char = '*';

type Step = (usize, usize, usize);

/// 보호할 글 한 조각(한 문단 안). `offset`·`length`는 그 문단의 글자 번호다.
#[derive(Clone, Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrivateInfoRange {
    pub section: usize,
    pub para: usize,
    #[serde(default)]
    pub path: Vec<PrivateInfoStep>,
    pub offset: usize,
    pub length: usize,
    /// 한컴 표시 형식으로 보일 글(보호할 글의 제어 문자가 아닌 글자마다 한 글자). 없으면 모두 보호 문자다.
    #[serde(default)]
    pub display: Option<String>,
}

#[derive(Clone, Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrivateInfoStep {
    pub control_index: usize,
    pub cell_index: usize,
    pub cell_para_index: usize,
}

/// 찾기에 쓰는 문단 하나. `protected`는 이미 보호한 글자 범위다.
#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PrivateInfoParagraph {
    pub section: usize,
    pub para: usize,
    pub path: Vec<ControlCodeStep>,
    pub text: String,
    pub protected: Vec<[usize; 2]>,
    /// 보호 필드가 아닌 필드(하이퍼링크·누름틀 등)의 글자 범위. 숨은 설명 안 필드는 필드 목록에 없어 여기서만 안다.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<[usize; 2]>,
    /// 바탕쪽 번호. 있으면 `para`는 그 바탕쪽의 문단 번호다(`private_info_paragraphs_deep_native`만 준다).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub master: Option<usize>,
}

/// 보호 필드 하나의 자리.
struct Protected {
    section: usize,
    para: usize,
    steps: Vec<Step>,
    control: usize,
    command: String,
}

/// 원래 글자를 암호화한 필드 명령을 만든다.
fn build_command(original: &[u16], password: &str, mark: char) -> String {
    let mut plain: Vec<u16> = PREFIX.encode_utf16().collect();
    plain.extend_from_slice(original);
    let units = plain.len();
    let mut bytes: Vec<u8> = plain.iter().flat_map(|u| u.to_le_bytes()).collect();
    // 한컴 CHncEncryption::EncryptBuffer처럼 0으로 8바이트, 다시 16바이트 배수까지 채운다.
    bytes.resize(bytes.len().div_ceil(16) * 16, 0);
    let cipher = crate::password_crypto::Hwp5Key::legacy(password.as_bytes()).encrypt(&bytes);
    let encoded = base64::engine::general_purpose::STANDARD.encode(&cipher);
    // 한컴 HncAsciiToBase64는 72글자마다 줄을 바꾼다.
    let mut wrapped = String::with_capacity(encoded.len() + encoded.len() / 72);
    for (i, ch) in encoded.chars().enumerate() {
        if i > 0 && i % 72 == 0 {
            wrapped.push('\n');
        }
        wrapped.push(ch);
    }
    private_info_command(cipher.len(), units, &wrapped, &mark.to_string())
}

/// 보호 필드 명령 문자열을 조립한다(HWPX 매개변수에서 되살릴 때도 쓴다).
pub(crate) fn private_info_command(
    encrypt_length: usize,
    decrypt_length: usize,
    encoded: &str,
    mark: &str,
) -> String {
    let body = format!(
        "EncryptMode:int:4 EncryptLength:int:{} DecryptLength:int:{} EncryptString:wstring:{}:{} MarkChar:wstring:{}:{} ",
        encrypt_length,
        decrypt_length,
        encoded.chars().count(),
        encoded,
        mark.chars().count(),
        mark
    );
    format!("PrivateInfo:set:{}:{} ", body.chars().count(), body)
}

/// HWPX `<hp:parameters>`. 한컴 HWPX 필터처럼 명령 항목을 이름 붙은 매개변수로 푼다.
pub(crate) fn private_info_hwpx_parameters(command: &str) -> Option<String> {
    let item = |name| command_item(command, name);
    let mode = match item("EncryptMode")?.trim() {
        "4" => "AES_CFB1".to_string(),
        other => other.to_string(),
    };
    let esc = crate::serializer::hwpx::utils::xml_escape;
    Some(format!(
        concat!(
            r#"<hp:parameters cnt="5" name="">"#,
            r#"<hp:stringParam name="EncryptMode">{}</hp:stringParam>"#,
            r#"<hp:integerParam name="EncryptLength">{}</hp:integerParam>"#,
            r#"<hp:integerParam name="DecryptLength">{}</hp:integerParam>"#,
            r#"<hp:stringParam name="EncryptString">{}</hp:stringParam>"#,
            r#"<hp:stringParam name="MarkChar">{}</hp:stringParam>"#,
            r#"</hp:parameters>"#,
        ),
        esc(&mode),
        item("EncryptLength")?.trim(),
        item("DecryptLength")?.trim(),
        esc(&item("EncryptString")?),
        esc(&item("MarkChar").unwrap_or_else(|| DEFAULT_MARK.to_string())),
    ))
}

/// HWPX 매개변수 트리에서 보호 필드 명령을 되살린다.
pub(crate) fn private_info_command_from_parameters(
    list: &crate::model::control::ParameterList,
) -> Option<String> {
    use crate::model::control::Parameter;
    let value = |key: &str| {
        list.items.iter().find_map(|p| match p {
            Parameter::String { name, value, .. } if name.as_deref() == Some(key) => {
                Some(value.clone())
            }
            Parameter::Integer { name, value } if name.as_deref() == Some(key) => {
                Some(value.to_string())
            }
            _ => None,
        })
    };
    if !matches!(value("EncryptMode")?.trim(), "AES_CFB1" | "4") {
        return None;
    }
    Some(private_info_command(
        value("EncryptLength")?.trim().parse().ok()?,
        value("DecryptLength")?.trim().parse().ok()?,
        &value("EncryptString")?,
        &value("MarkChar").unwrap_or_else(|| DEFAULT_MARK.to_string()),
    ))
}

/// 명령 `이름:형:길이:값`에서 항목 값을 꺼낸다(int는 길이 없이 값).
pub(crate) fn command_item(command: &str, name: &str) -> Option<String> {
    let chars: Vec<char> = command.chars().collect();
    let key: Vec<char> = format!("{name}:").chars().collect();
    let mut i = 0;
    while i + key.len() <= chars.len() {
        let at_start = i == 0 || matches!(chars[i - 1], ' ' | ':');
        if at_start && chars[i..i + key.len()] == key[..] {
            let rest: String = chars[i + key.len()..].iter().collect();
            let (kind, after) = rest.split_once(':')?;
            if kind == "wstring" {
                let (len, value) = after.split_once(':')?;
                let len: usize = len.parse().ok()?;
                return Some(value.chars().take(len).collect());
            }
            return Some(after.split(' ').next()?.to_string());
        }
        i += 1;
    }
    None
}

/// 명령을 암호로 풀어 원래 글자(UTF-16)를 준다. 암호가 틀리면 `None`.
fn decrypt_command(command: &str, password: &str) -> Option<Vec<u16>> {
    if command_item(command, "EncryptMode")?.trim() != "4" {
        return None;
    }
    let units: usize = command_item(command, "DecryptLength")?
        .trim()
        .parse()
        .ok()?;
    let encoded: String = command_item(command, "EncryptString")?
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    let cipher = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .ok()?;
    let plain = crate::password_crypto::Hwp5Key::legacy(password.as_bytes()).decrypt(&cipher);
    let mut text: Vec<u16> = plain
        .chunks_exact(2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
        .collect();
    let prefix: Vec<u16> = PREFIX.encode_utf16().collect();
    if !text.starts_with(&prefix) {
        return None;
    }
    text.truncate(units.max(prefix.len()));
    // 한컴처럼 평문 안의 NUL에서 끝낸다.
    if let Some(end) = text.iter().position(|&u| u == 0) {
        text.truncate(end);
    }
    Some(text.split_off(prefix.len()))
}

/// 다른 프로그램이 원래 글에 함께 넣은 제어 문자를 본문 파서처럼 읽는다. 글로 둘 수 없는 제어 문자는 `None`이다.
fn original_character(c: char) -> Option<char> {
    match c {
        '\t' | '\n' => Some(c),
        '\u{18}' => Some('\u{00ad}'),
        '\u{1e}' => Some('\u{00a0}'),
        '\u{1f}' => Some('\u{2007}'),
        _ => ((c as u32) > 0x1f).then_some(c),
    }
}

fn is_private_field(control: &Control) -> Option<&Field> {
    match control {
        Control::Field(f) if f.field_type == FieldType::PrivateInfoSecurity => Some(f),
        _ => None,
    }
}

/// 문단과 그 안 개체의 문단을 문서 차례로 훑는다. `deep`이면 숨은 설명 안도 훑는다.
fn walk_paragraph<'a>(
    p: &'a Paragraph,
    section: usize,
    para: usize,
    path: &mut Vec<ControlCodeStep>,
    deep: bool,
    visit: &mut dyn FnMut(&'a Paragraph, usize, usize, &[ControlCodeStep]),
) {
    visit(p, section, para, path);
    for (ci, control) in p.controls.iter().enumerate() {
        for (cell, area, apply_to, paragraphs) in child_lists(control, deep) {
            for (i, child) in paragraphs.iter().enumerate() {
                path.push(ControlCodeStep {
                    control_index: ci,
                    cell_index: cell,
                    cell_para_index: i,
                    area,
                    apply_to,
                });
                walk_paragraph(child, section, para, path, deep, visit);
                path.pop();
            }
        }
    }
}

/// 문단에서 필드가 덮는 글자 범위와 보호 필드인지. 여러 문단에 걸친 메모·링크 등은 이 문단의 끝까지, 또는 처음부터다.
fn field_extents(p: &Paragraph) -> Vec<(bool, [usize; 2])> {
    let private = |ci: usize| p.controls.get(ci).and_then(is_private_field).is_some();
    let closed = p
        .field_ranges
        .iter()
        .map(|r| (private(r.control_idx), [r.start_char_idx, r.end_char_idx]));
    let len = p.text.chars().count();
    let ends = p
        .orphan_field_ends
        .iter()
        .map(|end| (false, [0, end.char_idx]));
    let positions = p.control_edit_positions();
    let open = p.controls.iter().enumerate().filter_map(|(ci, control)| {
        let spans_out = matches!(control, Control::Field(_))
            && !p.field_ranges.iter().any(|r| r.control_idx == ci);
        spans_out.then(|| (private(ci), [positions[ci].min(len), len]))
    });
    closed.chain(ends).chain(open).collect()
}

/// 찾기 목록의 한 문단. 글이 없는 문단은 넣지 않는다.
fn listed_paragraph(
    p: &Paragraph,
    section: usize,
    para: usize,
    path: &[ControlCodeStep],
    master: Option<usize>,
) -> Option<PrivateInfoParagraph> {
    if p.text.is_empty() {
        return None;
    }
    let ranges = |private: bool| {
        field_extents(p)
            .into_iter()
            .filter(|&(is_private, _)| is_private == private)
            .map(|(_, range)| range)
            .collect()
    };
    Some(PrivateInfoParagraph {
        section,
        para,
        path: path.to_vec(),
        text: p.text.clone(),
        protected: ranges(true),
        fields: ranges(false),
        master,
    })
}

fn steps_of(path: &[ControlCodeStep]) -> Vec<Step> {
    path.iter()
        .map(|s| (s.control_index, s.cell_index, s.cell_para_index))
        .collect()
}

/// 문서에 개인 정보 보호 필드가 있는지(HWP FileHeader 속성 bit 13).
pub(crate) fn document_has_private_info(document: &crate::model::document::Document) -> bool {
    let mut found = false;
    for (section, s) in document.sections.iter().enumerate() {
        for (para, p) in s.paragraphs.iter().enumerate() {
            walk_paragraph(
                p,
                section,
                para,
                &mut Vec::new(),
                true,
                &mut |p, _, _, _| {
                    found |= p.controls.iter().any(|c| is_private_field(c).is_some());
                },
            );
        }
    }
    found
}

impl DocumentCore {
    fn walk_private_paragraphs<'a>(
        &'a self,
        deep: bool,
        visit: &mut dyn FnMut(&'a Paragraph, usize, usize, &[ControlCodeStep]),
    ) {
        for (section, s) in self.document.sections.iter().enumerate() {
            for (para, p) in s.paragraphs.iter().enumerate() {
                walk_paragraph(p, section, para, &mut Vec::new(), deep, visit);
            }
        }
    }

    /// 문서의 보호 필드. 숨은 설명 안의 보호도 세어야 암호 변경과 해제가 그 글을 남기지 않는다.
    fn protected_fields(&self) -> Vec<Protected> {
        let mut out = Vec::new();
        self.walk_private_paragraphs(true, &mut |p, section, para, path| {
            for range in &p.field_ranges {
                if let Some(field) = p.controls.get(range.control_idx).and_then(is_private_field) {
                    out.push(Protected {
                        section,
                        para,
                        steps: steps_of(path),
                        control: range.control_idx,
                        command: field.command.clone(),
                    });
                }
            }
        });
        out
    }

    /// 개인 정보 찾기에 쓰는 문단(본문·표 셀·글상자·캡션·머리말·꼬리말·각주·미주) 글과 이미 보호한 범위.
    pub fn private_info_paragraphs_native(&self) -> Vec<PrivateInfoParagraph> {
        let mut out = Vec::new();
        self.walk_private_paragraphs(false, &mut |p, section, para, path| {
            out.extend(listed_paragraph(p, section, para, path, None));
        });
        out
    }

    /// [`Self::private_info_paragraphs_native`]에 숨은 설명 안 문단과 바탕쪽(`master`) 문단을 더한 목록.
    /// 구역마다 본문 차례 다음 바탕쪽 차례다. 캐럿을 둘 수 없는 이 자리의 글도 문단 주소로
    /// [`Self::mask_text_at_path`]가 바꾼다(바탕쪽 안 개체는 바탕쪽 뿌리 경로).
    pub fn private_info_paragraphs_deep_native(&self) -> Vec<PrivateInfoParagraph> {
        let mut out = Vec::new();
        for (section, s) in self.document.sections.iter().enumerate() {
            let masters = s.section_def.master_pages.iter().enumerate();
            let lists = std::iter::once((None, &s.paragraphs))
                .chain(masters.map(|(slot, master)| (Some(slot), &master.paragraphs)));
            for (master, paragraphs) in lists {
                for (para, p) in paragraphs.iter().enumerate() {
                    let mut path = Vec::new();
                    walk_paragraph(p, section, para, &mut path, true, &mut |p, _, _, path| {
                        out.extend(listed_paragraph(p, section, para, path, master));
                    });
                }
            }
        }
        out
    }

    /// 문서의 개인 정보 보호 필드 수.
    pub fn private_info_count_native(&self) -> usize {
        self.protected_fields().len()
    }

    /// 보호 암호가 맞는지 본다. 보호한 글이 없으면 `false`.
    pub fn check_private_info_password_native(&self, password: &str) -> bool {
        self.protected_fields()
            .first()
            .is_some_and(|f| decrypt_command(&f.command, password).is_some())
    }

    /// 조각마다 글자를 보호 문자로 바꾸고 원래 글을 암호화한 보호 필드로 감싼다. 보호한 수를 준다.
    ///
    /// 문서에 이미 보호한 글이 있으면 같은 암호여야 한다(한컴은 문서에 암호 하나를 둔다).
    pub fn protect_private_info_native(
        &mut self,
        ranges: &[PrivateInfoRange],
        password: &str,
        mark: char,
    ) -> Result<usize, HwpError> {
        let invalid = |m: &str| HwpError::InvalidField(m.to_string());
        if password.chars().count() < 5 {
            return Err(invalid("보호 암호는 5글자 이상이어야 합니다"));
        }
        if (mark as u32) <= 0x1f {
            return Err(invalid("보호 문자를 확인해 주세요"));
        }
        if self.private_info_count_native() > 0
            && !self.check_private_info_password_native(password)
        {
            return Err(invalid("개인 정보 보호 암호가 맞지 않습니다"));
        }
        #[allow(clippy::type_complexity)]
        let mut ranges: Vec<(usize, usize, Vec<Step>, usize, usize, Option<Vec<char>>)> = ranges
            .iter()
            .filter(|r| r.length > 0)
            .map(|r| {
                let steps = r
                    .path
                    .iter()
                    .map(|s| (s.control_index, s.cell_index, s.cell_para_index))
                    .collect();
                let display = r.display.as_ref().map(|d| d.chars().collect());
                (
                    r.section,
                    r.para,
                    steps,
                    r.offset,
                    r.offset + r.length,
                    display,
                )
            })
            .collect();
        // 같은 문단의 뒤 조각부터 감싸야 앞 조각의 글자 번호가 그대로다.
        ranges.sort_by(|a, b| b.cmp(a));
        ranges.dedup();
        for pair in ranges.windows(2) {
            let (later, earlier) = (&pair[0], &pair[1]);
            if later.0 == earlier.0
                && later.1 == earlier.1
                && later.2 == earlier.2
                && earlier.4 > later.3
            {
                return Err(invalid("보호할 범위가 겹칩니다"));
            }
        }
        // 모두 확인한 뒤에 바꾼다.
        for (section, para, steps, start, end, display) in &ranges {
            let p = self.code_paragraph_mut(*section, *para, steps)?;
            if *end > p.text.chars().count() {
                return Err(invalid("보호할 범위가 문단 끝을 넘습니다"));
            }
            let units: usize = p
                .text
                .chars()
                .skip(*start)
                .take(end - start)
                .filter(|&c| (c as u32) > 0x1f)
                .map(char::len_utf16)
                .sum();
            if units == 0 {
                return Err(invalid("보호할 글자가 없습니다"));
            }
            if units > MAX_PROTECTED_UNITS {
                return Err(invalid("한 번에 보호할 수 있는 글자는 1024자까지입니다"));
            }
            if let Some(display) = display {
                let shown = p
                    .text
                    .chars()
                    .skip(*start)
                    .take(end - start)
                    .filter(|&c| (c as u32) > 0x1f)
                    .count();
                if display.len() != shown || display.iter().any(|&c| (c as u32) <= 0x1f) {
                    return Err(invalid("표시 형식이 보호할 글과 맞지 않습니다"));
                }
            }
            // 필드 경계를 가로지르거나 보호한 글이 들었으면 감싸지 않는다.
            for (private, [from, to]) in field_extents(p) {
                if private && from < *end && *start < to {
                    return Err(HwpError::refusal(
                        "이미 보호한 글은 다시 보호할 수 없습니다.",
                    ));
                }
                if [from, to].iter().any(|at| *start < *at && *at < *end) {
                    return Err(HwpError::refusal(
                        "메모나 링크 같은 필드에 일부만 걸친 글은 보호할 수 없습니다.",
                    ));
                }
            }
            // 저장 슬롯이 필드 범위와 어긋난 문단 하나 때문에 문서 전체의 보호가 멈추지 않게, 화면에 보이는
            // 범위에 맞춰 슬롯을 다시 놓는다. 그래도 맞지 않으면 아무것도 보호하지 않고 멈춘다.
            if raw_slot_gaps(p).is_err() {
                let mut seated = p.clone();
                seated.rebuild_char_offsets(&seated.slot_positions());
                raw_slot_gaps(&seated)?;
                *p = seated;
            }
        }
        let mut field_id = self.next_click_here_field_id();
        let mut body = Vec::new();
        let mut nested = Vec::new();
        let mut sections = Vec::new();
        for (section, para, steps, start, end, display) in &ranges {
            let p = self.code_paragraph_mut(*section, *para, steps)?;
            let chars: Vec<char> = p.text.chars().collect();
            let mut original = Vec::new();
            // 표시 형식이 있으면 그 글자를, 없으면 보호 문자를 보인다. 원래 글은 모두 암호화해 둔다.
            let mut shown = display.iter().flatten();
            // 글자마다 제자리에서 가리므로 그 글자의 자리는 그대로다.
            let marks = p.marks.clone();
            let mut changes = Vec::new();
            for (i, &ch) in chars.iter().enumerate().take(*end).skip(*start) {
                if (ch as u32) <= 0x1f {
                    continue;
                }
                let mut buf = [0u16; 2];
                original.extend_from_slice(ch.encode_utf16(&mut buf));
                let visible = shown.next().copied().unwrap_or(mark);
                if visible != ch {
                    changes.push((i, visible));
                }
            }
            p.replace_characters_in_place(&changes);
            p.marks = marks;
            let field = Field {
                field_type: FieldType::PrivateInfoSecurity,
                command: build_command(&original, password, mark),
                field_id,
                ctrl_id: tags::FIELD_PRIVATE_INFO,
                ..Default::default()
            };
            field_id += 1;
            crate::document_core::queries::memo_query::insert_memo_field_in_para(
                p, *start, *end, field, false,
            )
            .map_err(|e| invalid(&e.message))?;
            sections.push(*section);
            if steps.is_empty() {
                body.push((*section, *para));
            } else {
                nested.push((*section, *para, steps.clone()));
            }
        }
        // 고친 구역은 원본 스트림을 버려야 HWP 저장에 보호가 남는다.
        for &section in &sections {
            self.document.sections[section].raw_stream = None;
        }
        if !ranges.is_empty() {
            self.document.discard_saved_previews();
        }
        self.reflow_after_code_erase(body, nested, &sections);
        self.paginate_if_needed();
        self.invalidate_page_tree_cache();
        Ok(ranges.len())
    }

    /// 보호 암호로 모든 보호 필드를 풀어 원래 글로 되돌린다. 푼 수를 준다. 암호가 틀리면 아무것도
    /// 바꾸지 않고 오류를 낸다.
    pub fn unprotect_private_info_native(&mut self, password: &str) -> Result<usize, HwpError> {
        let fields = self.protected_fields();
        let mut originals = Vec::with_capacity(fields.len());
        for f in &fields {
            originals.push(decrypt_command(&f.command, password).ok_or_else(|| {
                HwpError::InvalidField("개인 정보 보호 암호가 맞지 않습니다".into())
            })?);
        }
        let mut body = Vec::new();
        let mut nested = Vec::new();
        let mut sections = Vec::new();
        // 뒤 필드부터 걷어야 앞 필드의 컨트롤 번호가 그대로다.
        for (f, original) in fields.iter().zip(originals).rev() {
            let p = self.code_paragraph_mut(f.section, f.para, &f.steps)?;
            let range = p
                .field_ranges
                .iter()
                .find(|r| r.control_idx == f.control)
                .map(|r| (r.start_char_idx, r.end_char_idx))
                .ok_or_else(|| {
                    HwpError::InvalidField("보호 필드 자리를 찾을 수 없습니다".into())
                })?;
            if !p.unwrap_field_control(f.control) {
                return Err(HwpError::InvalidField(
                    "보호 필드 자리를 찾을 수 없습니다".into(),
                ));
            }
            // 한컴처럼 보이는 글자마다 평문의 다음 글자로 되돌린다(제어 문자는 그대로 둔다).
            let mut source = char::decode_utf16(original.iter().copied())
                .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER));
            let chars: Vec<char> = p.text.chars().collect();
            let marks = p.marks.clone();
            let mut changes = Vec::new();
            for (i, &ch) in chars.iter().enumerate().take(range.1).skip(range.0) {
                if (ch as u32) <= 0x1f {
                    continue;
                }
                let Some(next) = source.next() else { break };
                match original_character(next) {
                    // 탭은 저장 폭이 8유닛이고 폭 기록도 따로 있어 제자리에서 바꾸지 않는다.
                    Some('\t') => {
                        p.replace_text_inheriting_char_shapes(i, 1, "\t");
                    }
                    Some(next) if next != ch => changes.push((i, next)),
                    _ => {}
                }
            }
            p.replace_characters_in_place(&changes);
            p.marks = marks;
            Self::remap_active_field_control(
                &mut self.active_field,
                f.section,
                f.para,
                &f.steps,
                |index| match index.cmp(&f.control) {
                    std::cmp::Ordering::Less => Some(index),
                    std::cmp::Ordering::Equal => None,
                    std::cmp::Ordering::Greater => Some(index - 1),
                },
            );
            sections.push(f.section);
            if f.steps.is_empty() {
                body.push((f.section, f.para));
            } else {
                nested.push((f.section, f.para, f.steps.clone()));
            }
        }
        if !fields.is_empty() {
            for &section in &sections {
                self.document.sections[section].raw_stream = None;
            }
            self.reflow_after_code_erase(body, nested, &sections);
            self.paginate_if_needed();
            self.invalidate_page_tree_cache();
        }
        Ok(fields.len())
    }

    /// 보호 암호를 바꾼다. 현재 암호가 틀리면 아무것도 바꾸지 않는다. 다시 암호화한 수를 준다.
    pub fn change_private_info_password_native(
        &mut self,
        current: &str,
        next: &str,
    ) -> Result<usize, HwpError> {
        if next.chars().count() < 5 {
            return Err(HwpError::InvalidField(
                "보호 암호는 5글자 이상이어야 합니다".into(),
            ));
        }
        let fields = self.protected_fields();
        let mut commands = Vec::with_capacity(fields.len());
        for f in &fields {
            let original = decrypt_command(&f.command, current).ok_or_else(|| {
                HwpError::InvalidField("개인 정보 보호 암호가 맞지 않습니다".into())
            })?;
            let mark = command_item(&f.command, "MarkChar")
                .and_then(|m| m.chars().next())
                .unwrap_or(DEFAULT_MARK);
            commands.push(build_command(&original, next, mark));
        }
        for (f, command) in fields.iter().zip(commands) {
            let p = self.code_paragraph_mut(f.section, f.para, &f.steps)?;
            if let Some(Control::Field(field)) = p.controls.get_mut(f.control) {
                field.command = command;
                field.raw_parameters_xml = None;
                field.parameters = Default::default();
            }
            self.document.sections[f.section].raw_stream = None;
        }
        Ok(fields.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 저장된 자리가 어긋난 문단 하나 때문에 모두 보호가 멈추지 않는다. 배포본에는 쪽을 나눌 때의 확인이 없어
    /// 이 문단이 그대로 들어온다.
    #[test]
    fn a_paragraph_with_misplaced_slots_does_not_stop_the_batch() {
        let mut core = DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();
        let text = "연락 01012345678 또는 01087654321 끝";
        core.insert_text_native(0, 0, 0, text).unwrap();
        core.insert_memo_at(0, 0, 3, 14, "쓴이", "메모").unwrap();
        let p = &mut core.document.sections[0].paragraphs[0];
        for offset in &mut p.char_offsets[14..] {
            *offset -= 8;
        }
        assert!(raw_slot_gaps(p).is_err());
        let ranges = [3, 18].map(|offset| PrivateInfoRange {
            section: 0,
            para: 0,
            path: vec![],
            offset,
            length: 11,
            display: None,
        });
        assert_eq!(
            core.protect_private_info_native(&ranges, "secret1", '*')
                .unwrap(),
            2
        );
        let p = &core.document.sections[0].paragraphs[0];
        assert_eq!(p.stream_disagreement(), None);
        let memo = (p.field_ranges.iter())
            .find(|r| matches!(&p.controls[r.control_idx], Control::Field(f) if f.is_memo()))
            .unwrap();
        assert_eq!((memo.start_char_idx, memo.end_char_idx), (3, 14));
        core.unprotect_private_info_native("secret1").unwrap();
        assert_eq!(core.document.sections[0].paragraphs[0].text, text);
    }

    #[test]
    fn command_round_trips_with_password() {
        let original: Vec<u16> = "010-1234-5678".encode_utf16().collect();
        let command = build_command(&original, "secret1", '*');
        assert!(command.starts_with("PrivateInfo:set:"));
        assert_eq!(command_item(&command, "EncryptMode").as_deref(), Some("4"));
        assert_eq!(command_item(&command, "MarkChar").as_deref(), Some("*"));
        // 머리말 33글자 + 13글자, 92바이트를 16바이트 배수로 채운다.
        assert_eq!(
            command_item(&command, "DecryptLength").as_deref(),
            Some("46")
        );
        assert_eq!(
            command_item(&command, "EncryptLength").as_deref(),
            Some("96")
        );
        // 문서 암호 표기가 바뀌어도 기존 개인 정보 보호 필드의 암호문은 유지한다.
        let korean = build_command(&original, "테스트1234", '*');
        assert_eq!(
            command_item(&korean, "EncryptString")
                .unwrap()
                .replace('\n', ""),
            concat!(
                "TJ4jNslx/CNPvBKotA816m4uejX1k/HxGYh/7Wx40F5zXoY4FUkwEoLe4vaUJSj1",
                "YAwaWvw7fi5XwxkPxts/UMOjVUJr4TgGuRRRw8oXP4kU9k0v1AiJeTkjiykxaooC"
            )
        );
        assert_eq!(
            decrypt_command(&korean, "테스트1234").as_ref(),
            Some(&original)
        );
        assert_eq!(decrypt_command(&command, "secret1"), Some(original));
        assert_eq!(decrypt_command(&command, "wrong!"), None);
    }

    #[test]
    fn set_length_counts_body_chars() {
        let command = build_command(&[0x41], "abcde", '*');
        let rest = command.strip_prefix("PrivateInfo:set:").unwrap();
        let (len, body) = rest.split_once(':').unwrap();
        assert_eq!(body.chars().count(), len.parse::<usize>().unwrap() + 1);
        assert!(body.ends_with("MarkChar:wstring:1:*  "));
    }

    fn blank_with(text: &str) -> DocumentCore {
        let mut core = DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();
        core.insert_text_native(0, 0, 0, text).unwrap();
        core
    }

    fn range(offset: usize, length: usize) -> PrivateInfoRange {
        PrivateInfoRange {
            section: 0,
            para: 0,
            path: Vec::new(),
            offset,
            length,
            display: None,
        }
    }

    fn body_text(core: &DocumentCore) -> String {
        core.document.sections[0].paragraphs[0].text.clone()
    }

    #[test]
    fn protect_masks_and_unprotect_restores() {
        let mut core = blank_with("전화 010-1234-5678 끝");
        let count = core
            .protect_private_info_native(&[range(3, 13)], "secret1", '*')
            .unwrap();
        assert_eq!(count, 1);
        assert_eq!(body_text(&core), "전화 ************* 끝");
        assert_eq!(core.private_info_count_native(), 1);
        let paragraphs = core.private_info_paragraphs_native();
        assert_eq!(paragraphs[0].protected, vec![[3, 16]]);
        // 문서의 보호 암호와 다르면 더 보호하지 않는다.
        assert!(core
            .protect_private_info_native(&[range(0, 2)], "other12", '*')
            .is_err());
        // 이미 보호한 글은 다시 보호하지 않는다.
        assert!(core
            .protect_private_info_native(&[range(4, 2)], "secret1", '*')
            .is_err());
        assert!(core.unprotect_private_info_native("wrong12").is_err());
        assert_eq!(body_text(&core), "전화 ************* 끝");
        assert_eq!(core.unprotect_private_info_native("secret1").unwrap(), 1);
        assert_eq!(body_text(&core), "전화 010-1234-5678 끝");
        assert_eq!(core.private_info_count_native(), 0);
    }

    /// 우리는 제어 문자를 암호문에 넣지 않지만 다른 프로그램이 만든 필드에는 들어 있을 수 있다.
    #[test]
    fn unprotect_restores_control_characters_of_the_original() {
        let mut core = blank_with("앞 1234567 뒤");
        core.protect_private_info_native(&[range(2, 7)], "secret1", '*')
            .unwrap();
        let foreign: Vec<u16> = "가\t나\u{1e}다\u{1}라".encode_utf16().collect();
        for control in &mut core.document.sections[0].paragraphs[0].controls {
            if let Control::Field(field) = control {
                field.command = build_command(&foreign, "secret1", '*');
            }
        }
        assert_eq!(core.unprotect_private_info_native("secret1").unwrap(), 1);
        assert_eq!(body_text(&core), "앞 가\t나\u{a0}다*라 뒤");
        core.check_position_marks_native().unwrap();
        for bytes in [
            core.export_hwp_native().unwrap(),
            core.export_hwpx_native().unwrap(),
        ] {
            let back = DocumentCore::from_bytes(&bytes).unwrap();
            assert_eq!(body_text(&back), "앞 가\t나\u{a0}다*라 뒤");
        }
    }

    #[test]
    fn protected_fields_survive_hwp_and_hwpx_round_trip() {
        let mut core = blank_with("메일 a@b.kr 번호 123");
        core.protect_private_info_native(&[range(3, 6), range(13, 3)], "secret1", '#')
            .unwrap();
        assert_eq!(body_text(&core), "메일 ###### 번호 ###");
        core.change_private_info_password_native("secret1", "next123")
            .unwrap();
        let hwp = core.export_hwp_native().unwrap();
        // FileHeader 속성 bit 13(개인 정보 보안 문서).
        assert_eq!(hwp_header_flags(&hwp) & 0x2000, 0x2000);
        let hwpx = core.export_hwpx_native().unwrap();
        for bytes in [hwp, hwpx] {
            let mut back = DocumentCore::from_bytes(&bytes).unwrap();
            assert_eq!(body_text(&back), "메일 ###### 번호 ###");
            assert_eq!(back.private_info_count_native(), 2);
            assert!(!back.check_private_info_password_native("secret1"));
            assert!(back.check_private_info_password_native("next123"));
            assert_eq!(back.unprotect_private_info_native("next123").unwrap(), 2);
            assert_eq!(body_text(&back), "메일 a@b.kr 번호 123");
            let plain = back.export_hwp_native().unwrap();
            assert_eq!(hwp_header_flags(&plain) & 0x2000, 0);
            // 연 HWP의 원본 스트림을 버려야 풀기와 다시 보호하기가 저장에 남는다.
            let mut reread = DocumentCore::from_bytes(&plain).unwrap();
            assert_eq!(body_text(&reread), "메일 a@b.kr 번호 123");
            assert_eq!(reread.private_info_count_native(), 0);
            reread
                .protect_private_info_native(&[range(3, 6)], "again12", '*')
                .unwrap();
            let saved = reread.export_hwp_native().unwrap();
            let protected = DocumentCore::from_bytes(&saved).unwrap();
            assert_eq!(body_text(&protected), "메일 ****** 번호 123");
            assert_eq!(protected.private_info_count_native(), 1);
        }
    }

    #[test]
    fn private_info_protection_discards_hwp_preview() {
        protection_discards_previews(true);
    }

    #[test]
    fn private_info_protection_discards_hwpx_preview() {
        protection_discards_previews(false);
    }

    fn protection_discards_previews(hwp: bool) {
        use crate::model::document::{Preview, PreviewImage, PreviewImageFormat};

        let secret = "private.person@example.test";
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(2, 1, image::Rgba([64, 128, 160, 255]))
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        let png = png.into_inner();
        let mut core = blank_with(secret);
        let doc = core.document_mut();
        doc.preview = Some(Preview {
            text: Some(secret.into()),
            image: Some(PreviewImage {
                format: PreviewImageFormat::Png,
                data: png.clone(),
            }),
        });
        doc.hwpx_aux_entries.extend([
            ("Preview/PrvText.txt".into(), secret.as_bytes().to_vec()),
            ("Preview/PrvImage.png".into(), png.clone()),
        ]);
        let save = |core: &DocumentCore| {
            if hwp {
                core.export_hwp_native()
            } else {
                core.export_hwpx_native()
            }
            .unwrap()
        };
        let mut reopened = DocumentCore::from_bytes(&save(&core)).unwrap();
        assert_eq!(
            saved_preview(&reopened, hwp),
            (Some(secret), Some(png.as_slice()))
        );
        reopened
            .protect_private_info_native(&[range(0, secret.len())], "secret1", '*')
            .unwrap();
        let saved = DocumentCore::from_bytes(&save(&reopened)).unwrap();
        assert_eq!(body_text(&saved), "*".repeat(secret.len()));
        let (text, image) = saved_preview(&saved, hwp);
        assert_eq!(
            (
                text.is_some_and(|text| text.contains(secret)),
                image == Some(png.as_slice()),
            ),
            (false, false),
            "보호 전 미리보기 보존 여부 (원문, 이미지)"
        );
    }

    fn saved_preview(core: &DocumentCore, hwp: bool) -> (Option<&str>, Option<&[u8]>) {
        let doc = core.document();
        if hwp {
            (
                doc.preview.as_ref().and_then(|p| p.text.as_deref()),
                doc.preview
                    .as_ref()
                    .and_then(|p| p.image.as_ref())
                    .map(|image| image.data.as_slice()),
            )
        } else {
            (
                doc.hwpx_aux_entry("Preview/PrvText.txt")
                    .and_then(|text| std::str::from_utf8(text).ok()),
                doc.hwpx_aux_entry("Preview/PrvImage.png"),
            )
        }
    }

    #[test]
    fn display_format_masks_part_and_unprotect_restores() {
        let mut core = blank_with("전화 010-1234-5678 끝");
        let shown = |display: &str| PrivateInfoRange {
            display: Some(display.to_string()),
            ..range(3, 13)
        };
        // 보이는 글자 수가 다르면 보호하지 않는다.
        assert!(core
            .protect_private_info_native(&[shown("010-****")], "secret1", '*')
            .is_err());
        core.protect_private_info_native(&[shown("010-****-5678")], "secret1", '*')
            .unwrap();
        assert_eq!(body_text(&core), "전화 010-****-5678 끝");
        assert_eq!(
            core.private_info_paragraphs_native()[0].protected,
            vec![[3, 16]]
        );
        let hwpx = core.export_hwpx_native().unwrap();
        let mut back = DocumentCore::from_bytes(&hwpx).unwrap();
        assert_eq!(back.unprotect_private_info_native("secret1").unwrap(), 1);
        assert_eq!(body_text(&back), "전화 010-1234-5678 끝");
    }

    #[test]
    fn header_and_footnote_text_is_found_and_protected() {
        let mut core = blank_with("본문");
        core.create_header_footer_native(0, true, 0).unwrap();
        core.insert_text_in_header_footer_native(0, true, 0, 0, 0, "머리 010-1111-2222")
            .unwrap();
        core.insert_footnote_native(0, 0, 2).unwrap();
        let note = core.document.sections[0].paragraphs[0]
            .controls
            .iter()
            .position(|c| matches!(c, Control::Footnote(_)))
            .unwrap();
        core.insert_text_in_footnote_native(0, 0, note, 0, 0, "각주 a@b.kr")
            .unwrap();
        let found = core.private_info_paragraphs_native();
        let target = |area: &str, text: &str| {
            let p = found
                .iter()
                .find(|p| p.path.first().is_some_and(|s| s.area == area))
                .unwrap_or_else(|| panic!("{area} 문단이 없습니다"));
            let offset = p
                .text
                .find(text)
                .map(|at| p.text[..at].chars().count())
                .unwrap();
            PrivateInfoRange {
                section: p.section,
                para: p.para,
                path: p
                    .path
                    .iter()
                    .map(|s| PrivateInfoStep {
                        control_index: s.control_index,
                        cell_index: s.cell_index,
                        cell_para_index: s.cell_para_index,
                    })
                    .collect(),
                offset,
                length: text.chars().count(),
                display: None,
            }
        };
        let ranges = [
            target("header", "010-1111-2222"),
            target("footnote", "a@b.kr"),
        ];
        assert_eq!(
            core.protect_private_info_native(&ranges, "secret1", '*')
                .unwrap(),
            2
        );
        let texts = |core: &DocumentCore| {
            core.private_info_paragraphs_native()
                .into_iter()
                .filter(|p| !p.path.is_empty())
                .map(|p| p.text)
                .collect::<Vec<_>>()
        };
        // 새 각주 문단은 번호 자리 빈칸 둘을 끝에 둔다.
        let has = |core: &DocumentCore, text: &str| texts(core).iter().any(|t| t.contains(text));
        assert!(has(&core, "머리 *************"), "{:?}", texts(&core));
        assert!(has(&core, "각주 ******"), "{:?}", texts(&core));
        for bytes in [
            core.export_hwp_native().unwrap(),
            core.export_hwpx_native().unwrap(),
        ] {
            let mut back = DocumentCore::from_bytes(&bytes).unwrap();
            assert_eq!(back.private_info_count_native(), 2);
            assert_eq!(back.unprotect_private_info_native("secret1").unwrap(), 2);
            assert!(has(&back, "머리 010-1111-2222"), "{:?}", texts(&back));
            assert!(has(&back, "각주 a@b.kr"), "{:?}", texts(&back));
        }
    }

    fn hwp_header_flags(hwp: &[u8]) -> u32 {
        let mut cfb = cfb::CompoundFile::open(std::io::Cursor::new(hwp)).unwrap();
        let mut header = Vec::new();
        std::io::Read::read_to_end(&mut cfb.open_stream("/FileHeader").unwrap(), &mut header)
            .unwrap();
        u32::from_le_bytes(header[36..40].try_into().unwrap())
    }

    #[test]
    fn base64_wraps_every_72_chars() {
        let original: Vec<u16> = "가".repeat(200).encode_utf16().collect();
        let command = build_command(&original, "abcde", '*');
        let encoded = command_item(&command, "EncryptString").unwrap();
        assert!(encoded.split('\n').all(|line| line.len() <= 72));
        assert!(encoded.contains('\n'));
        assert_eq!(decrypt_command(&command, "abcde"), Some(original));
    }
}
