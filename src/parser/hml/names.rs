//! HWPML 이름과 HWP5 코드의 대응표. 읽기(`reader`)와 쓰기(`serializer::hml`)가 함께 쓴다.
//!
//! 근거는 HWPML 명세(2.2 기본 속성 값)와 한컴 2024(13.0)가 HWPX를 `HWPML2X`로 옮긴 결과다.
//! OWPML과 달리 `Dash`가 파선(2), `Dot`가 점선(3)이라 HWP5 코드와 이름이 그대로 맞는다.

/// 선 종류 코드(HWP5 표 27) 순서의 이름. 이중 물결(13)은 HWPML 이름이 없다 —
/// 한컴도 이 선을 HML로 저장하면 잃는다.
const LINE_TYPES: [&str; 18] = [
    "None",
    "Solid",
    "Dash",
    "Dot",
    "DashDot",
    "DashDotDot",
    "LongDash",
    "Circle",
    "DoubleSlim",
    "SlimThick",
    "ThickSlim",
    "SlimThickSlim",
    "Wave",
    "",
    "Thick3D",
    "ThickRev3D",
    "3D",
    "Rev3D",
];

/// 번호 모양 코드(HWP5 표 134) 순서의 이름. 0x80·0x81은 따로 둔다.
const NUMBER_FORMATS: [&str; 17] = [
    "Digit",
    "CircledDigit",
    "RomanCapital",
    "RomanSmall",
    "LatinCapital",
    "LatinSmall",
    "CircledLatinCapital",
    "CircledLatinSmall",
    "HangulSyllable",
    "CircledHangulSyllable",
    "HangulJamo",
    "CircledHangulJamo",
    "HangulPhonetic",
    "Ideograph",
    "CircledIdeograph",
    "DecagonCircle",
    "DecagonCircleHanja",
];

/// 무늬 코드(`HatchStyle`의 저장값) 순서의 이름.
const HATCH_STYLES: [&str; 6] = [
    "Horizontal",
    "Vertical",
    "Slash",
    "BackSlash",
    "Cross",
    "CrossDiagonal",
];

/// 쪽 번호 자리 코드(HWP5 표 150 bit 8~11) 순서의 이름(명세 표 169).
const PAGE_NUMBER_POSITIONS: [&str; 11] = [
    "None",
    "TopLeft",
    "TopCenter",
    "TopRight",
    "BottomLeft",
    "BottomCenter",
    "BottomRight",
    "OutsideTop",
    "OutsideBottom",
    "InsideTop",
    "InsideBottom",
];

/// 덧말 정렬 코드(HWP5 문단 정렬 번호) 순서의 이름(명세 `AlignmentType1`).
const RUBY_ALIGNS: [&str; 6] = [
    "Justify",
    "Left",
    "Right",
    "Center",
    "Distribute",
    "DistributeSpace",
];

/// 문단 세로 정렬 코드(HWP5 표 46 bit 20~21) 순서의 이름(명세 표 59).
const PARA_VERTICALS: [&str; 4] = ["Baseline", "Top", "Center", "Bottom"];

/// 탭 종류 코드(HWP5 표 37) 순서의 이름(명세 표 52).
const TAB_TYPES: [&str; 4] = ["Left", "Right", "Center", "Decimal"];

/// 문단 머리 정렬 코드(HWP5 표 41 bit 0~1) 순서의 이름(명세 표 55).
const HEAD_ALIGNS: [&str; 3] = ["Left", "Center", "Right"];

/// 칸과 글상자의 세로 정렬 코드 순서의 이름.
const VERTICAL_ALIGNS: [&str; 3] = ["Top", "Center", "Bottom"];

/// 구역과 칸의 글 방향. 0 가로, 1 영문 눕힘, 2 영문 세움.
const TEXT_DIRECTIONS: [&str; 3] = ["0", "1", "2"];

/// 구역 쪽 번호 시작(HWP5 표 130 bit 20~21) 순서의 이름.
const PAGE_STARTS_ON: [&str; 3] = ["Both", "Odd", "Even"];

/// 제책 방법(HWP5 표 131 bit 1~2) 순서의 이름.
const GUTTER_TYPES: [&str; 3] = ["LeftOnly", "LeftRight", "TopBottom"];

fn code_of(names: &[&str], value: &str) -> Option<u8> {
    names
        .iter()
        .position(|name| !name.is_empty() && *name == value)
        .map(|index| index as u8)
}

fn name_of(names: &[&'static str], code: usize) -> Option<&'static str> {
    names.get(code).copied().filter(|name| !name.is_empty())
}

pub(crate) fn line_type_code(value: &str) -> Option<u8> {
    code_of(&LINE_TYPES, value)
}

pub(crate) fn line_type_name(code: u8) -> Option<&'static str> {
    name_of(&LINE_TYPES, usize::from(code))
}

/// 외곽선은 선 종류 가운데 `DashDotDot`(5)까지만 이름이 있다.
/// 한컴은 긴 파선·원형 점선 외곽선을 HML에 쓰지 않는다.
pub(crate) fn outline_type_code(value: &str) -> Option<u8> {
    line_type_code(value).filter(|code| *code <= 5)
}

pub(crate) fn outline_type_name(code: u8) -> Option<&'static str> {
    line_type_name(code).filter(|_| code <= 5)
}

pub(crate) fn number_format_code(value: &str) -> Option<u8> {
    match value {
        "Symbol" => Some(0x80),
        "UserChar" => Some(0x81),
        _ => code_of(&NUMBER_FORMATS, value),
    }
}

pub(crate) fn number_format_name(code: u8) -> Option<&'static str> {
    match code {
        0x80 => Some("Symbol"),
        0x81 => Some("UserChar"),
        _ => name_of(&NUMBER_FORMATS, usize::from(code)),
    }
}

pub(crate) fn hatch_style_code(value: &str) -> Option<i32> {
    code_of(&HATCH_STYLES, value).map(i32::from)
}

pub(crate) fn hatch_style_name(pattern_type: i32) -> Option<&'static str> {
    usize::try_from(pattern_type)
        .ok()
        .and_then(|code| name_of(&HATCH_STYLES, code))
}

pub(crate) fn page_number_position_code(value: &str) -> Option<u8> {
    code_of(&PAGE_NUMBER_POSITIONS, value)
}

pub(crate) fn page_number_position_name(code: u8) -> Option<&'static str> {
    name_of(&PAGE_NUMBER_POSITIONS, usize::from(code))
}

pub(crate) fn ruby_align_code(value: &str) -> Option<u8> {
    code_of(&RUBY_ALIGNS, value)
}

pub(crate) fn ruby_align_name(code: u8) -> Option<&'static str> {
    name_of(&RUBY_ALIGNS, usize::from(code))
}

pub(crate) fn para_vertical_code(value: &str) -> Option<u8> {
    code_of(&PARA_VERTICALS, value)
}

pub(crate) fn para_vertical_name(code: u8) -> Option<&'static str> {
    name_of(&PARA_VERTICALS, usize::from(code))
}

pub(crate) fn tab_type_code(value: &str) -> Option<u8> {
    code_of(&TAB_TYPES, value)
}

pub(crate) fn tab_type_name(code: u8) -> Option<&'static str> {
    name_of(&TAB_TYPES, usize::from(code))
}

pub(crate) fn head_align_code(value: &str) -> Option<u8> {
    code_of(&HEAD_ALIGNS, value)
}

pub(crate) fn head_align_name(code: u8) -> Option<&'static str> {
    name_of(&HEAD_ALIGNS, usize::from(code))
}

pub(crate) fn text_direction_code(value: &str) -> Option<u8> {
    code_of(&TEXT_DIRECTIONS, value)
}

pub(crate) fn text_direction_name(code: u8) -> Option<&'static str> {
    name_of(&TEXT_DIRECTIONS, usize::from(code))
}

pub(crate) fn page_starts_on_code(value: &str) -> Option<u8> {
    code_of(&PAGE_STARTS_ON, value)
}

pub(crate) fn page_starts_on_name(code: u8) -> Option<&'static str> {
    name_of(&PAGE_STARTS_ON, usize::from(code))
}

pub(crate) fn gutter_type_code(value: &str) -> Option<u8> {
    code_of(&GUTTER_TYPES, value)
}

pub(crate) fn gutter_type_name(code: u8) -> Option<&'static str> {
    name_of(&GUTTER_TYPES, usize::from(code))
}

pub(crate) fn vertical_align_code(value: &str) -> Option<u8> {
    code_of(&VERTICAL_ALIGNS, value)
}

/// 탭 채움은 선 종류 가운데 삼중선(11)까지만 쓴다.
pub(crate) fn tab_leader_code(value: &str) -> Option<u8> {
    line_type_code(value).filter(|code| *code <= 11)
}
