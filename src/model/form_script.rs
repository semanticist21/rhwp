//! Bounded HWP counted UTF-16 script sources shared by execution and cross-format preservation.
use crate::error::HwpError;
use crate::model::document::Document;
const MAX_SCRIPT_BYTES: usize = 1_048_576;
fn invalid() -> HwpError {
    HwpError::InvalidField("FORM_ACTION_INVALID: invalid or excessive form action".into())
}

fn utf16(bytes: &[u8]) -> Result<String, HwpError> {
    if bytes.len() > MAX_SCRIPT_BYTES || !bytes.len().is_multiple_of(2) {
        return Err(invalid());
    }
    String::from_utf16(
        &bytes
            .chunks_exact(2)
            .map(|b| u16::from_le_bytes([b[0], b[1]]))
            .collect::<Vec<_>>(),
    )
    .map(|s| s.trim_start_matches('\u{feff}').to_owned())
    .map_err(|_| invalid())
}

/// [#8374] `extra_streams` 의 `Scripts/DefaultJScript` 가 deflate 형태인가.
///
/// HWP5 파서는 스트림을 파일에 저장된 그대로 담으므로 FileHeader 압축 비트가 권위다 — 비트가
/// 꺼진 문서는 스크립트도 압축하지 않고 저장한다. HWPX 파서 등 다른 생산자는 이 스트림을
/// HWP5 압축형으로 합성하므로(`parser::hwpx::contract_streams`, 문서 헤더는 비압축) 헤더
/// 비트와 무관하게 압축형이다.
pub(crate) fn script_stream_compressed(document: &Document) -> bool {
    document.header.compressed
        || document.provenance.format != crate::model::provenance::SourceFormat::Hwp5
}

/// 배포용 문서는 Scripts 도 DISTRIBUTE_DOC_DATA 봉투로 싼다(HWP5 4.2.13).
fn is_distribution_envelope(bytes: &[u8]) -> bool {
    bytes.starts_with(
        &(u32::from(crate::parser::tags::HWPTAG_DISTRIBUTE_DOC_DATA) | (256 << 20)).to_le_bytes(),
    )
}

/// 압축형 `DefaultJScript` 를 원문으로 푼다. 해제 결과도 스크립트 상한으로 묶는다.
fn inflate_script_stream(bytes: &[u8]) -> Result<Vec<u8>, HwpError> {
    use std::io::Read;
    let mut raw = Vec::new();
    flate2::read::DeflateDecoder::new(bytes)
        .take((MAX_SCRIPT_BYTES + 1) as u64)
        .read_to_end(&mut raw)
        .map_err(|_| invalid())?;
    if raw.len() > MAX_SCRIPT_BYTES {
        return Err(invalid());
    }
    Ok(raw)
}

/// [#8374] HWP5 로 저장할 때 `DefaultJScript` 의 형태를 대상 파일의 압축 비트에 맞춘다.
///
/// 원본 형태(`script_stream_compressed`)와 대상 비트가 같거나 배포용 봉투면 `None`(그대로 쓴다).
/// 다르면 풀거나 압축한 바이트를 돌려준다 — HWPX 출처 문서를 비압축 HWP 로 쓰면 합성 압축형
/// 스크립트가 비압축 파일 안에 그대로 실려 다시 읽을 때 원문으로 해석된다. 변환할 수 없는
/// 원본은 저장을 실패시켜 잘못된 압축 형식이나 잘린 스크립트를 기록하지 않는다.
pub(crate) fn script_stream_for_hwp(
    document: &Document,
    bytes: &[u8],
    target_compressed: bool,
) -> Result<Option<Vec<u8>>, HwpError> {
    if bytes.is_empty()
        || script_stream_compressed(document) == target_compressed
        || is_distribution_envelope(bytes)
    {
        return Ok(None);
    }
    if target_compressed {
        use std::io::Write;
        let mut encoder =
            flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(bytes).map_err(|_| invalid())?;
        Ok(Some(encoder.finish().map_err(|_| invalid())?))
    } else {
        Ok(Some(inflate_script_stream(bytes)?))
    }
}

fn counted_payload(data: &[u8]) -> Option<()> {
    let first = usize::try_from(u32::from_le_bytes(data.get(..4)?.try_into().ok()?))
        .ok()?
        .checked_mul(2)?;
    let second_at = 4usize.checked_add(first)?;
    let second = usize::try_from(u32::from_le_bytes(
        data.get(second_at..second_at.checked_add(4)?)?
            .try_into()
            .ok()?,
    ))
    .ok()?
    .checked_mul(2)?;
    let end = second_at.checked_add(4)?.checked_add(second)?;
    (data.get(end..)? == [0, 0, 0, 0, 0, 0, 0, 0, 255, 255, 255, 255]).then_some(())
}

// 암호로 저장할 때는 한컴이 압축을 한 번 푼 뒤 원문을 읽을 수 있어야 한다.
// 여는 경로에서 허용하는 압축 비트와 실제 형태가 다른 문서도 같은 규칙을 따른다.
pub(crate) fn needs_password_compression(doc: &Document, bytes: &[u8]) -> bool {
    !is_distribution_envelope(bytes)
        && (counted_payload(bytes).is_some()
            || (!script_stream_compressed(doc) && inflate_script_stream(bytes).is_err()))
}

/// 머리말, 본문, 그 뒤 나머지 파트의 원문. 스트림이 없으면 모두 비어 있다.
type ScriptParts = (Vec<u8>, Vec<u8>, Vec<u8>);

pub(crate) fn script_parts_from_streams(
    document: &Document,
) -> Result<(Vec<u8>, Vec<u8>), HwpError> {
    let (header, source, _) = split_script_stream(document)?;
    Ok((header, source))
}

fn split_script_stream(document: &Document) -> Result<ScriptParts, HwpError> {
    let compressed = script_stream_compressed(document);
    let Some((_, bytes)) = document
        .extra_streams
        .iter()
        .find(|(path, _)| path.trim_start_matches('/') == "Scripts/DefaultJScript")
    else {
        return Ok(Default::default());
    };
    if bytes.len() > MAX_SCRIPT_BYTES {
        return Err(invalid());
    }
    // Distribution documents wrap Scripts too (HWP5 section 4.2.13). The
    // self-describing record remains after convert_to_editable clears the
    // document flag, so inspect the stream contract, not that mutable flag.
    // Bound the stored input above and the decrypted/decompressed result here.
    // 형태는 문서의 FileHeader 압축 비트가 정한다(#8374). 꼬리까지 닫힌 원문은 비트와
    // 무관하게 그대로 받고, 비압축 문서의 deflate 스트림도 풀어 읽는다.
    let raw = if is_distribution_envelope(bytes) {
        crate::parser::crypto::decrypt_viewtext_section_limited(bytes, compressed, MAX_SCRIPT_BYTES)
            .map_err(|_| invalid())?
    } else if counted_payload(bytes).is_some() {
        bytes.clone()
    } else if compressed {
        inflate_script_stream(bytes)?
    } else {
        inflate_script_stream(bytes).unwrap_or_else(|_| bytes.clone())
    };
    if raw.len() > MAX_SCRIPT_BYTES {
        return Err(invalid());
    }
    let mut offset = 0usize;
    let mut part = || -> Result<Vec<u8>, HwpError> {
        let count_end = offset.checked_add(4).ok_or_else(invalid)?;
        let count = u32::from_le_bytes(
            raw.get(offset..count_end)
                .ok_or_else(invalid)?
                .try_into()
                .map_err(|_| invalid())?,
        ) as usize;
        offset = count_end;
        let end = offset
            .checked_add(count.checked_mul(2).ok_or_else(invalid)?)
            .ok_or_else(invalid)?;
        let bytes = raw.get(offset..end).ok_or_else(invalid)?;
        if char::decode_utf16(
            bytes
                .chunks_exact(2)
                .map(|pair| u16::from_le_bytes([pair[0], pair[1]])),
        )
        .any(|ch| ch.is_err())
        {
            return Err(invalid());
        }
        let decoded = bytes.to_vec();
        offset = end;
        Ok(decoded)
    };
    let (header, source) = (part()?, part()?);
    Ok((header, source, raw[offset..].to_vec()))
}

pub(crate) fn script_sources_from_streams(
    document: &Document,
) -> Result<(String, String), HwpError> {
    let (header, source) = script_parts_from_streams(document)?;
    Ok((utf16(&header)?, utf16(&source)?))
}

pub(crate) fn scripts(document: &Document) -> Result<(String, String), HwpError> {
    match (
        document.hwpx_aux_entry("Scripts/headerScripts"),
        document.hwpx_aux_entry("Scripts/sourceScripts"),
    ) {
        (Some(header), Some(source)) => Ok((utf16(header)?, utf16(source)?)),
        _ => script_sources_from_streams(document),
    }
}

/// 한컴 스크립트 머리말의 기본 줄. 양식 개체 변수는 이 `Document`에서 이름으로 찾는다.
const SCRIPT_HEADER_BASE: [&str; 2] = [
    "var Documents = XHwpDocuments;",
    "var Document = Documents.Active_XHwpDocument;",
];

/// 스크립트에 그대로 쓸 수 있는 JScript 식별자인지 본다. 양식 이름이 스크립트 변수 이름이 된다.
fn script_identifier(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|c| c.is_alphabetic() || c == '_' || c == '$')
        && chars.all(|c| c.is_alphabetic() || c.is_ascii_digit() || c == '_' || c == '$')
}

/// 변수 이름으로 쓰면 스크립트 전체가 깨지거나 머리말의 전역을 가리는 이름.
const SCRIPT_RESERVED: [&str; 39] = [
    "break",
    "case",
    "catch",
    "class",
    "const",
    "continue",
    "debugger",
    "default",
    "delete",
    "do",
    "else",
    "enum",
    "export",
    "extends",
    "false",
    "finally",
    "for",
    "function",
    "if",
    "import",
    "in",
    "instanceof",
    "new",
    "null",
    "return",
    "super",
    "switch",
    "this",
    "throw",
    "true",
    "try",
    "typeof",
    "var",
    "void",
    "while",
    "with",
    "Document",
    "Documents",
    "XHwpDocuments",
];

/// 여는 따옴표 다음부터 JScript 문자열을 읽는다. 이스케이프를 푼 글과 닫는 따옴표의 바이트 자리다.
fn string_literal(rest: &str, quote: char) -> Option<(String, usize)> {
    let mut text = Vec::new();
    let mut chars = rest.char_indices().peekable();
    loop {
        let c = match chars.next()? {
            (_, '\\') => match chars.next()?.1 {
                'n' => '\n',
                'r' => '\r',
                't' => '\t',
                'b' => '\u{8}',
                'f' => '\u{c}',
                'v' => '\u{b}',
                '0' => '\0',
                kind @ ('x' | 'u') => {
                    let digits: String = (0..if kind == 'x' { 2 } else { 4 })
                        .map(|_| chars.next().map(|(_, c)| c))
                        .collect::<Option<_>>()?;
                    // 이모지는 두 이스케이프로 나뉘므로 UTF-16으로 모은 뒤 글자로 바꾼다.
                    text.push(u16::from_str_radix(&digits, 16).ok()?);
                    continue;
                }
                // 역슬래시로 이은 줄은 글에 들지 않는다.
                '\r' => {
                    chars.next_if(|&(_, c)| c == '\n');
                    continue;
                }
                '\n' | '\u{2028}' | '\u{2029}' => continue,
                c => c,
            },
            (at, c) if c == quote => return Some((String::from_utf16(&text).ok()?, at)),
            (_, '\n' | '\r') => return None,
            (_, c) => c,
        };
        text.extend_from_slice(c.encode_utf16(&mut [0; 2]));
    }
}

/// `이름.InsertString("글", 번호);` 한 줄을 읽는다. 줄에 그 호출 하나만 있을 때만 읽고,
/// 글의 JScript 이스케이프를 푼다. 목록을 읽는 쪽과 다시 쓰는 쪽이 같은 줄을 본다.
pub(crate) fn insert_string_call(line: &str, name: &str) -> Option<(String, usize)> {
    let rest = line
        .trim()
        .strip_prefix(name)?
        .strip_prefix(".InsertString(")?
        .trim_start()
        .strip_prefix('"')?;
    let (text, end) = string_literal(rest, '"')?;
    let rest = rest[end + 1..].trim_start().strip_prefix(',')?.trim_start();
    let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    let index = rest[..digits].parse().ok()?;
    let rest = rest[digits..].trim_start().strip_prefix(')')?.trim_start();
    rest.strip_prefix(';')
        .unwrap_or(rest)
        .trim()
        .is_empty()
        .then_some((text, index))
}

/// 점 다음 글이 양식 개체에 보이는 글을 넣는 `InsertString("`, `Text = "`, `Caption += "`이면 따옴표의 자리.
fn shown_text_quote(after_dot: &str) -> Option<usize> {
    let code = after_dot.trim_start();
    let rest = match code.strip_prefix("InsertString") {
        Some(rest) => rest.trim_start().strip_prefix('(')?,
        None => {
            let rest = ["Text", "Caption"]
                .iter()
                .find_map(|name| code.strip_prefix(name))?
                .trim_start();
            rest.strip_prefix('+').unwrap_or(rest).strip_prefix('=')?
        }
    };
    let rest = rest.trim_start_matches(|c: char| c == '(' || c.is_whitespace());
    rest.starts_with(['"', '\''])
        .then(|| after_dot.len() - rest.len())
}

/// 스크립트가 양식 개체에 넣어 보이는 글을 `(개체 이름, 글)`로 차례로 넘기고, 바뀐 글만 다시 쓴다.
/// 콤보 상자 목록은 양식 개체가 아니라 여기에만 있다. 읽을 수 없는 스크립트는 건너뛴다.
pub(crate) fn edit_shown_texts(
    document: &mut Document,
    edit: &mut dyn FnMut(&str, &mut String) -> Result<(), HwpError>,
) -> Result<(), HwpError> {
    let Ok((header, source)) = scripts(document) else {
        return Ok(());
    };
    let (mut out, mut copied, mut at) = (String::new(), 0, 0);
    while let Some(dot) = source[at..].find('.').map(|i| at + i) {
        at = dot + 1;
        let Some(open) = shown_text_quote(&source[at..]).map(|i| at + i) else {
            continue;
        };
        let quote = if source[open..].starts_with('"') {
            '"'
        } else {
            '\''
        };
        let Some((old, len)) = string_literal(&source[open + 1..], quote) else {
            continue;
        };
        let owner = source[..dot]
            .trim_end()
            .rsplit(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '$')))
            .next()
            .unwrap_or_default();
        let mut text = old.clone();
        edit(owner, &mut text)?;
        at = open + 1 + len;
        if text == old {
            continue;
        }
        out.push_str(&source[copied..=open]);
        for c in text.chars() {
            if c.is_control() || matches!(c, '\u{2028}' | '\u{2029}') {
                out.push_str(&format!("\\u{:04x}", c as u32));
                continue;
            }
            if c == '\\' || c == quote {
                out.push('\\');
            }
            out.push(c);
        }
        copied = at;
    }
    if copied == 0 {
        return Ok(());
    }
    out.push_str(&source[copied..]);
    store_scripts(document, &header, &out)
}

/// 한컴 HWPX는 머리말·본문 두 파트로 스크립트를 둔다. 다른 이름의 파트만 있으면 저장할 곳이 맞지 않는다.
fn standard_script_parts(document: &Document) -> bool {
    let has = |part: &str| document.hwpx_aux_entry(part).is_some();
    !document
        .hwpx_aux_entries
        .iter()
        .any(|(path, _)| path.starts_with("Scripts/"))
        || (has("Scripts/headerScripts") && has("Scripts/sourceScripts"))
}

/// 스크립트를 고쳐 저장할 수 있는지. 배포용 봉투와 한컴 형식이 아닌 파트는 고치지 못한다.
pub(crate) fn scripts_writable(document: &Document) -> bool {
    standard_script_parts(document)
        && !document.extra_streams.iter().any(|(path, bytes)| {
            path.trim_start_matches('/') == "Scripts/DefaultJScript"
                && is_distribution_envelope(bytes)
        })
}

/// 콤보 상자 목록을 문서 스크립트의 `InsertString` 줄로 다시 쓴다(한컴 도움말 양식 개체 도구 상자).
///
/// 같은 이름의 `InsertString` 줄이 있으면 첫 줄 자리에서 새 목록으로 바꾸고, 없으면 한컴 견본처럼
/// 스크립트 끝의 블록에 `ResetContent()`와 함께 넣는다. 머리말에 그 이름의 변수 선언이 없으면 더한다.
/// 빈 목록은 그 이름의 줄과 이 함수가 더한 블록·변수 선언을 지운다(이름을 바꿀 때 옛 이름을 치운다).
/// 글은 JScript 문자열로 이스케이프하고 줄 바꿈·제어 문자는 받지 않는다.
/// 직접 짠 스크립트(반복문, 작은따옴표, 한 줄에 여러 문장)의 목록 줄은 지우지 않고 고치기를 거절한다.
pub(crate) fn set_combo_box_items(
    document: &mut Document,
    name: &str,
    items: &[String],
) -> Result<(), HwpError> {
    // 사용자가 고칠 수 있는 값이라 접두사 없는 안내로 돌려준다.
    let refuse = |message: &str| HwpError::Refusal(message.into());
    if !script_identifier(name) {
        // 식별자가 아닌 이름의 목록 줄은 스크립트에 있을 수 없으니 지울 것도 없다.
        if items.is_empty() {
            return Ok(());
        }
        return Err(refuse(
            "목록을 쓰려면 이름을 글자로 시작하고 글자·숫자·밑줄로만 지어 주세요",
        ));
    }
    if SCRIPT_RESERVED.contains(&name) {
        return Err(refuse(
            "스크립트가 쓰는 낱말이나 Document 같은 이름에는 목록을 쓸 수 없습니다. 이름을 바꿔 주세요",
        ));
    }
    if items.len() > 4096 || items.iter().any(|item| item.chars().count() > 255) {
        return Err(refuse(
            "목록 항목은 한 줄에 255자까지, 4096개까지 넣을 수 있습니다",
        ));
    }
    if items.iter().any(|item| {
        item.chars()
            .any(|c| c.is_control() || c == '\u{2028}' || c == '\u{2029}')
    }) {
        return Err(refuse(
            "목록 항목에는 탭이나 줄 바꿈 같은 제어 문자를 넣을 수 없습니다",
        ));
    }
    if !standard_script_parts(document) {
        // 고칠 수 있는 입력이 아니라 아직 못 하는 경우라 안내가 아닌 오류다(docs/policy.md EDIT-007).
        return Err(HwpError::InvalidField(
            "한컴 형식이 아닌 스크립트 파트의 콤보 상자 목록은 아직 고치지 못합니다".into(),
        ));
    }
    let (mut header, source) = scripts(document)?;
    let nl = if source.is_empty() || source.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    // 줄은 \n으로만 나누고 줄 끝의 \r은 줄에 둔다. 새로 넣는 줄은 문서의 줄 끝을 따른다.
    let cr = &nl[..nl.len() - 1];
    let call = format!("{name}.InsertString(");
    let mut lines: Vec<String> = source.split('\n').map(str::to_owned).collect();
    if lines.iter().any(|line| {
        // `ComboBox`의 `Box`처럼 다른 이름의 끝과 겹친 자리는 이 이름의 호출이 아니다.
        line.match_indices(&call).any(|(at, _)| {
            !line[..at]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_alphanumeric() || matches!(c, '_' | '$' | '.'))
        }) && insert_string_call(line, name).is_none()
    }) {
        // 지우면 사용자가 짠 스크립트를 잃으므로 쓰지 않는다. 아직 못 하는 경우라 오류다.
        return Err(HwpError::InvalidField(
            "직접 짠 스크립트의 콤보 상자 목록은 아직 고치지 못합니다".into(),
        ));
    }
    let item_lines = |indent: &str| -> Vec<String> {
        items
            .iter()
            .enumerate()
            .map(|(index, item)| {
                let text = item.replace('\\', "\\\\").replace('"', "\\\"");
                format!("{indent}{call}\"{text}\",{index});{cr}")
            })
            .collect()
    };
    let first = lines
        .iter()
        .position(|line| insert_string_call(line, name).is_some());
    let reset = format!("{name}.ResetContent();");
    let var = format!("var {name} = Document.XHwpFormComboBoxs.ItemFromName(\"{name}\");");
    match first {
        Some(at) if items.is_empty() => {
            lines.retain(|line| insert_string_call(line, name).is_none());
            // 이 함수가 목록 앞에 넣은 `ResetContent()`와 그 블록 `{`·`}`가 비었으면 함께 치운다.
            let mut gone = at;
            if gone > 0 && lines[gone - 1].trim() == reset {
                gone -= 1;
                lines.remove(gone);
            }
            // 함수·조건문의 몸통이 아닌 맨 블록일 때만 치운다(앞줄이 없거나 빈 줄·문장 끝).
            if gone > 0
                && (gone < 2 || {
                    let before = lines[gone - 2].trim();
                    before.is_empty() || before.ends_with(';') || before.ends_with('}')
                })
                && lines.get(gone - 1).is_some_and(|line| line.trim() == "{")
                && lines.get(gone).is_some_and(|line| line.trim() == "}")
            {
                lines.drain(gone - 1..=gone);
            }
            header = header
                .split_inclusive('\n')
                .filter(|line| line.trim() != var)
                .collect();
        }
        Some(at) => {
            let indent = lines[at][..lines[at].len() - lines[at].trim_start().len()].to_owned();
            lines.retain(|line| insert_string_call(line, name).is_none());
            lines.splice(at..at, item_lines(&indent));
        }
        None if items.is_empty() => return Ok(()),
        None => {
            if lines.last().is_some_and(|line| line.is_empty()) {
                lines.pop();
            } else if let Some(line) = lines.last_mut().filter(|line| !line.ends_with('\r')) {
                // 줄 끝 없이 끝난 스크립트도 마지막 줄을 닫고 블록을 붙인다.
                line.push_str(cr);
            }
            lines.push(format!("{{{cr}"));
            lines.push(format!("{reset}{cr}"));
            lines.extend(item_lines(""));
            lines.push(format!("}}{cr}"));
            lines.push(String::new());
        }
    }
    let source = lines.join("\n");
    let declared = format!("var {name} ");
    if !items.is_empty()
        && !header
            .lines()
            .any(|line| line.trim_start().starts_with(&declared))
    {
        let mut out: Vec<String> = SCRIPT_HEADER_BASE
            .iter()
            .filter(|base| !header.contains(**base))
            .map(|base| (*base).to_owned())
            .collect();
        if !header.is_empty() {
            out.push(header.trim_end_matches(['\r', '\n']).to_owned());
        }
        out.push(var);
        header = out.join(nl) + nl;
    }
    store_scripts(document, &header, &source)
}

/// 고친 스크립트를 HWP `Scripts/DefaultJScript`(문서의 압축 형태)와 HWPX 스크립트 파트 모두에 쓴다.
fn store_scripts(document: &mut Document, header: &str, source: &str) -> Result<(), HwpError> {
    let encode =
        |text: &str| -> Vec<u8> { text.encode_utf16().flat_map(u16::to_le_bytes).collect() };
    // 한컴이 비워 두는 뒤쪽 파트와 글 앞의 BOM도 원본 것을 그대로 둔다.
    let (old_header, old_source, tail) = match split_script_stream(document) {
        Ok(parts) => parts,
        Err(_) => Default::default(),
    };
    let encode_like = |old: &[u8], text: &str| {
        let bom: &[u8] = if old.starts_with(&[0xff, 0xfe]) {
            &[0xff, 0xfe]
        } else {
            &[]
        };
        [bom, &encode(text)].concat()
    };
    let header_bytes = encode_like(&old_header, header);
    let source_bytes = encode_like(&old_source, source);
    let mut raw = Vec::with_capacity(header_bytes.len() + source_bytes.len() + 20);
    raw.extend_from_slice(&((header_bytes.len() / 2) as u32).to_le_bytes());
    raw.extend_from_slice(&header_bytes);
    raw.extend_from_slice(&((source_bytes.len() / 2) as u32).to_le_bytes());
    raw.extend_from_slice(&source_bytes);
    if tail.is_empty() {
        raw.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 0, 255, 255, 255, 255]);
    } else {
        raw.extend_from_slice(&tail);
    }
    if raw.len() > MAX_SCRIPT_BYTES {
        return Err(HwpError::Refusal(
            "스크립트가 1MB를 넘어 목록을 더 넣을 수 없습니다".into(),
        ));
    }
    let stored = if script_stream_compressed(document) {
        use std::io::Write;
        let mut encoder =
            flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(&raw).map_err(|_| invalid())?;
        encoder.finish().map_err(|_| invalid())?
    } else {
        raw
    };
    match document
        .extra_streams
        .iter_mut()
        .find(|(path, _)| path.trim_start_matches('/') == "Scripts/DefaultJScript")
    {
        // 배포용 스크립트는 봉투째 다시 만들 수 없으므로 고치지 않는다.
        Some((_, bytes)) if is_distribution_envelope(bytes) => {
            return Err(HwpError::Refusal(
                "배포용 문서의 스크립트는 고칠 수 없습니다".into(),
            ))
        }
        Some((_, bytes)) => *bytes = stored,
        None => document
            .extra_streams
            .push(("/Scripts/DefaultJScript".into(), stored)),
    }
    if !document
        .extra_streams
        .iter()
        .any(|(path, _)| path.trim_start_matches('/') == "Scripts/JScriptVersion")
    {
        document.extra_streams.push((
            "/Scripts/JScriptVersion".into(),
            crate::parser::hwpx::contract_streams::FALLBACK_SCRIPTS_JSCRIPT_VERSION.to_vec(),
        ));
    }
    // 한컴은 스크립트를 실제로 담은 HWP에 파일 머리 속성 bit 3(스크립트 저장)을 켠다.
    document.header.flags |= 0x08;
    if let Some(raw) = document
        .header
        .raw_data
        .as_mut()
        .filter(|raw| raw.len() >= 40)
    {
        raw[36] |= 0x08;
    }
    for (path, bytes) in &mut document.hwpx_aux_entries {
        match path.as_str() {
            "Scripts/headerScripts" => *bytes = encode_like(bytes, header),
            "Scripts/sourceScripts" => *bytes = encode_like(bytes, source),
            _ => {}
        }
    }
    Ok(())
}
