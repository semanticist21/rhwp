//! 손상된 곳을 빼고 연 문서인지 여는 동안 기억한다.
//!
//! 파서 여러 층이 읽지 못한 곳을 건너뛰고 나머지를 살린다. 그 사실을 잃으면 사용자가 빠진 내용을 모른 채
//! 원본에 덮어쓰므로, 문서를 여는 쪽이 [`Scope`]로 모아 `ParsedDocument::partially_read`에 남긴다.

use std::cell::{Cell, RefCell};
use std::io::Read;

thread_local! {
    static SKIPPED: Cell<bool> = const { Cell::new(false) };
    static MISSING: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// 이름을 적는 빠진 파일 수와 이름의 글자 수. 이름은 파일에서 온 믿을 수 없는 값이다.
const MOST_NAMED: usize = 1000;
const LONGEST_NAME: usize = 1000;

/// 읽지 못한 내용을 건너뛰었다고 남긴다.
pub(crate) fn mark(what: std::fmt::Arguments<'_>) {
    eprintln!("경고: 읽을 수 있는 부분만 연다 — {what}");
    SKIPPED.with(|skipped| skipped.set(true));
}

/// 패키지 파일 `part`의 내용을 하나도 읽지 못했다고 이름과 함께 남긴다.
pub(crate) fn mark_missing(part: &str, reason: &dyn std::fmt::Display) {
    mark(format_args!("{part}: {reason}"));
    MISSING.with_borrow_mut(|missing| name_missing(missing, [part]));
}

/// 다른 이름으로 알리기로 한 파일을 목록에서 뺀다. 일부만 읽었다는 표시는 남는다.
pub(crate) fn forget_missing(part: &str) {
    MISSING.with_borrow_mut(|missing| missing.retain(|name| name != part));
}

/// 빠진 파일의 이름을 목록에 더한다.
pub(crate) fn name_missing(
    missing: &mut Vec<String>,
    parts: impl IntoIterator<Item = impl AsRef<str>>,
) {
    for part in parts {
        let part: String = part.as_ref().chars().take(LONGEST_NAME).collect();
        if missing.len() < MOST_NAMED && !missing.contains(&part) {
            missing.push(part);
        }
    }
}

/// 문서 하나를 여는 범위. 끼워 넣은 문서를 열어도 바깥 문서의 표시를 지키고, 오류로 끝나도 새지 않는다.
pub(crate) struct Scope(bool, Vec<String>);

impl Scope {
    pub(crate) fn enter() -> Self {
        Self(SKIPPED.replace(false), MISSING.take())
    }

    pub(crate) fn partially_read(&self) -> bool {
        SKIPPED.with(Cell::get)
    }

    /// 읽지 못한 패키지 파일의 이름. 여러 구역이 함께 쓰는 파일도 한 번만 적는다.
    pub(crate) fn missing_parts(&self) -> Vec<String> {
        MISSING.with_borrow(Vec::clone)
    }
}

impl Drop for Scope {
    fn drop(&mut self) {
        SKIPPED.set(self.0);
        MISSING.set(std::mem::take(&mut self.1));
    }
}

/// 압축 데이터가 도중에 깨졌을 때 그 앞까지 푼 바이트. `max_bytes`를 넘으면 `None`이다.
///
/// 압축 풀기는 오류가 난 호출의 출력을 버리므로 작은 조각으로 읽어 잃는 양을 줄인다.
pub(crate) fn readable_prefix(mut reader: impl Read, max_bytes: usize) -> Option<Vec<u8>> {
    let mut output = Vec::new();
    let mut chunk = [0u8; 64];
    while let Ok(count @ 1..) = reader.read(&mut chunk) {
        output.extend_from_slice(&chunk[..count]);
        if output.len() > max_bytes {
            return None;
        }
    }
    Some(output)
}

/// 깨진 raw deflate·zlib 데이터에서 더 많이 푼 쪽. 한 바이트도 풀지 못하면 `None`이다.
pub(crate) fn inflate_prefix(data: &[u8], max_bytes: usize) -> Option<Vec<u8>> {
    let raw = readable_prefix(flate2::read::DeflateDecoder::new(data), max_bytes)?;
    let zlib = readable_prefix(flate2::read::ZlibDecoder::new(data), max_bytes)?;
    Some(if zlib.len() > raw.len() { zlib } else { raw }).filter(|output| !output.is_empty())
}
