//! 한컴이 커닝하는 상용 글꼴의 옛 `kern` 표 쌍 간격.
//!
//! 한컴 12.30 Mac은 글꼴의 옛 `kern` 표(format 0, 가로)만 읽는다. 커닝하는 글꼴은 Arial,
//! Times New Roman, 맑은 고딕, 함초롬바탕·돋움처럼 번들하지 않는 상용 글꼴이라, 설치
//! 글꼴에 기대면 컴퓨터마다 쪽 배치가 달라진다. 그래서 글꼴 파일 대신 쌍 간격만 싣는다
//! (사용자 결정 2026-12-01). 라틴 글에 쓰는 공백·라틴 글자·기호(U+0020..U+024F)와
//! 일반 구두점(U+2010..U+206F) 쌍만 남기고, 한컴이 당기지 않는 공백 뒤 쌍은 뺐다.
//! 데이터는 `scripts/extract_kern_pairs.py`로 뽑은 정렬된 6바이트 레코드(왼쪽 글자
//! u16, 오른쪽 글자 u16, 간격 i16, big-endian)다.
//!
//! 간격은 이름 붙은 글꼴의 em 단위 값이다. 줄 배치의 글자 폭도 같은 글꼴의 폭 표
//! (`font_metrics_data`)에서 오므로, 실제로 그리는 대체 글꼴의 advance에 맞춰
//! 다시 늘이거나 줄이지 않는다. 한컴과 같은 원점 격자에 같은 em 값을 더해야 쪽 배치가
//! 한컴과 같아지고, 대체 글꼴 글리프는 그 원점에 자기 폭대로 그린다.

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct BuiltinKernFace {
    pub units_per_em: u16,
    pairs: &'static [u8],
}

impl BuiltinKernFace {
    /// 두 글자 쌍의 간격(글꼴 단위). 표에 없으면 0이다.
    pub(crate) fn pair(&self, left: char, right: char) -> i16 {
        let (Ok(left), Ok(right)) = (u16::try_from(left as u32), u16::try_from(right as u32))
        else {
            return 0;
        };
        let key = (u32::from(left) << 16) | u32::from(right);
        let records = self.pairs.len() / 6;
        let record_key = |index: usize| {
            let at = index * 6;
            u32::from_be_bytes([
                self.pairs[at],
                self.pairs[at + 1],
                self.pairs[at + 2],
                self.pairs[at + 3],
            ])
        };
        let (mut low, mut high) = (0usize, records);
        while low < high {
            let middle = (low + high) / 2;
            match record_key(middle).cmp(&key) {
                std::cmp::Ordering::Less => low = middle + 1,
                std::cmp::Ordering::Greater => high = middle,
                std::cmp::Ordering::Equal => {
                    let at = middle * 6 + 4;
                    return i16::from_be_bytes([self.pairs[at], self.pairs[at + 1]]);
                }
            }
        }
        0
    }
}

macro_rules! face {
    ($name:ident, $units:expr, $file:literal) => {
        static $name: BuiltinKernFace = BuiltinKernFace {
            units_per_em: $units,
            pairs: include_bytes!(concat!("kerning_pairs/", $file)),
        };
    };
}

face!(ARIAL, 2048, "arial.bin");
face!(ARIAL_ITALIC, 2048, "arial-italic.bin");
face!(TIMES, 2048, "times.bin");
face!(TIMES_ITALIC, 2048, "times-italic.bin");
face!(MALGUN, 2048, "malgun.bin");
face!(HCR_BATANG, 1000, "hcr-batang.bin");
face!(HCR_DOTUM, 1000, "hcr-dotum.bin");

/// 글꼴 이름(쉼표 목록의 첫 이름)과 기울임으로 내장 쌍 표를 고른다.
///
/// 한컴 커닝은 한글 밖 언어에만 걸리므로 한글 slot(언어 0)에는 표를 주지 않는다.
/// 한컴 12.30 Mac은 굵게를 보통 글꼴로 합성해 그려 보통 글꼴의 쌍을 쓰고, 기울임은
/// Arial·Times New Roman만 기울임 글꼴과 그 쌍을 쓴다(26pt PDF 저장, 2026-12-01).
/// 맑은 고딕·함초롬의 기울임은 보통 글꼴을 기울여 그린다.
pub(crate) fn builtin_kern_face(
    font_family: &str,
    italic: bool,
    language_index: usize,
) -> Option<&'static BuiltinKernFace> {
    if language_index == 0 {
        return None;
    }
    let primary = font_family.split(',').next().unwrap_or("").trim();
    let primary = primary.trim_matches(|c| c == '"' || c == '\'');
    Some(match primary {
        "Arial" if italic => &ARIAL_ITALIC,
        "Arial" => &ARIAL,
        "Times New Roman" if italic => &TIMES_ITALIC,
        "Times New Roman" => &TIMES,
        "맑은 고딕" | "Malgun Gothic" => &MALGUN,
        "함초롬바탕" | "HCR Batang" => &HCR_BATANG,
        "함초롬돋움" | "HCR Dotum" => &HCR_DOTUM,
        _ => return None,
    })
}
